//! A card's tools: its `Query()` and `Mutation()` statements, which the host runs (react-lang's
//! toolProvider, lang-core's queryManager). A Query is called when the card is drawn, and again
//! whenever its tool or arguments change ($variables it reads, another Query's answer), on its
//! refresh interval, and on `@Run(query)`; until it first answers, it reads as its defaults, and
//! while it calls again, as its last answer. A Mutation is called only by `@Run(mutation)`: the
//! press's steps after it wait for its answer and stop if it fails, and it reads as
//! `{status: "idle" | "loading" | "success" | "error", data, error}`.
//!
//! Nothing here calls anything: [`Program::queries`](super::Program::queries) says which calls
//! the card wants, a press's [`Effect::Mutate`](super::Effect::Mutate) asks for one, and the host
//! hands back each answer to the [`Runtime`], from which the card is drawn again. Which tools a
//! card may name, and what they reach, is the host's to decide.

use std::collections::HashMap;

use super::Budget;
use super::eval::Eval;
use super::parse::ToolStatement;
use super::syntax::Ast;
use super::value::{Obj, V, from_serde, to_num, to_serde};

/// One call a card wants made: a Query's (to draw from) or a Mutation's (pressed).
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    /// The statement it's for (`inbox` in `inbox = Query(...)`).
    pub statement: String,
    pub tool: String,
    /// The arguments, a JSON object.
    pub args: serde_json::Value,
    /// A Query's refresh interval in seconds, when it has one.
    pub refresh: Option<f64>,
    /// What tells one call from another: the tool and its arguments.
    pub key: String,
}

/// A Mutation's state, as the card reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MutationStatus {
    #[default]
    Idle,
    Loading,
    Success,
    Error,
}

impl MutationStatus {
    fn word(self) -> &'static str {
        match self {
            MutationStatus::Idle => "idle",
            MutationStatus::Loading => "loading",
            MutationStatus::Success => "success",
            MutationStatus::Error => "error",
        }
    }
}

#[derive(Clone, Debug, Default)]
struct QueryState {
    key: String,
    /// The answer for `key`, once it has come.
    data: Option<V>,
    /// The answer before the key changed, read while the new one is on its way.
    prev: Option<V>,
    loading: bool,
    /// Asked again while a call was in flight: call once more when it lands.
    again: bool,
    error: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct MutationState {
    status: MutationStatus,
    data: Option<V>,
    error: Option<String>,
}

/// What a card's tools have answered: kept by the host beside the card's [`Store`](super::Store).
#[derive(Clone, Debug, Default)]
pub struct Runtime {
    queries: HashMap<String, QueryState>,
    mutations: HashMap<String, MutationState>,
}

/// The most a card may have of Query and Mutation statements together.
pub const MAX_TOOLS: usize = 32;

impl Runtime {
    /// The calls among `wanted` (from [`Program::queries`](super::Program::queries)) that
    /// should be made now: each Query whose tool or arguments changed, or that hasn't been
    /// called. Each is marked as on its way; the host makes it and hands the answer to
    /// [`Runtime::answered`].
    pub fn start(&mut self, wanted: &[ToolCall]) -> Vec<ToolCall> {
        let mut out = Vec::new();
        for call in wanted {
            let q = self.queries.entry(call.statement.clone()).or_default();
            if q.key == call.key && (q.loading || q.data.is_some() || q.error.is_some()) {
                continue;
            }
            if q.key != call.key && q.data.is_some() {
                q.prev = q.data.take();
            }
            q.key = call.key.clone();
            q.data = None;
            q.error = None;
            q.loading = true;
            out.push(call.clone());
        }
        let ids: Vec<&str> = wanted.iter().map(|c| c.statement.as_str()).collect();
        self.queries.retain(|id, _| ids.contains(&id.as_str()));
        out
    }

    /// Asks a Query again (`@Run(query)`, its refresh interval): the call to make, or None when
    /// one is on its way already (it's made once more when that lands) or the card has no such
    /// Query yet.
    pub fn refresh(&mut self, wanted: &[ToolCall], statement: &str) -> Option<ToolCall> {
        let call = wanted.iter().find(|c| c.statement == statement)?;
        let q = self.queries.entry(statement.to_string()).or_default();
        if q.loading && q.key == call.key {
            q.again = true;
            return None;
        }
        if q.key != call.key {
            q.prev = q.data.take().or(q.prev.take());
        }
        q.key = call.key.clone();
        q.loading = true;
        Some(call.clone())
    }

    /// A Query's answer (or why it failed) for the call with `key`. An answer for a call the
    /// card has moved on from is dropped. True when the card should be drawn again; `again` is
    /// set when it was asked again meanwhile, so the host calls once more.
    pub fn answered(
        &mut self,
        statement: &str,
        key: &str,
        answer: Result<serde_json::Value, String>,
    ) -> (bool, bool) {
        let Some(q) = self.queries.get_mut(statement) else {
            return (false, false);
        };
        if q.key != key {
            return (false, false);
        }
        q.loading = false;
        match answer {
            Ok(v) => {
                q.data = Some(from_serde(&v));
                q.prev = None;
                q.error = None;
            }
            Err(e) => {
                // A failed call keeps the last answer to read, and says why.
                q.data = q.data.take().or(q.prev.take());
                q.error = Some(e);
            }
        }
        let again = std::mem::take(&mut q.again);
        (true, again)
    }

    /// Marks a Mutation as on its way: false when it's on its way already, so the press
    /// stops there (as react-lang's fireMutation does).
    pub fn mutating(&mut self, statement: &str) -> bool {
        let m = self.mutations.entry(statement.to_string()).or_default();
        if m.status == MutationStatus::Loading {
            return false;
        }
        *m = MutationState {
            status: MutationStatus::Loading,
            ..Default::default()
        };
        true
    }

    /// A Mutation's answer. True when it succeeded, and the press goes on.
    pub fn mutated(&mut self, statement: &str, answer: Result<serde_json::Value, String>) -> bool {
        let m = self.mutations.entry(statement.to_string()).or_default();
        match answer {
            Ok(v) => {
                *m = MutationState {
                    status: MutationStatus::Success,
                    data: Some(from_serde(&v)),
                    error: None,
                };
                true
            }
            Err(e) => {
                *m = MutationState {
                    status: MutationStatus::Error,
                    data: None,
                    error: Some(e),
                };
                false
            }
        }
    }

    /// A Mutation's state.
    pub fn mutation(&self, statement: &str) -> MutationStatus {
        self.mutations
            .get(statement)
            .map(|m| m.status)
            .unwrap_or_default()
    }

    /// Whether any Query is on its way.
    pub fn loading(&self) -> bool {
        self.queries.values().any(|q| q.loading)
    }

    /// Whether a Query is on its way.
    pub fn query_loading(&self, statement: &str) -> bool {
        self.queries.get(statement).is_some_and(|q| q.loading)
    }

    /// Why each Query that failed last failed, by statement.
    pub fn errors(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = self
            .queries
            .iter()
            .filter_map(|(id, q)| q.error.clone().map(|e| (id.clone(), e)))
            .collect();
        out.sort();
        out
    }

    /// What a reference to a statement reads: a Query's answer (its last while another is on
    /// its way, or `defaults` before the first), or a Mutation's state.
    pub(crate) fn read(&self, statement: &str, mutation: bool, defaults: &V) -> V {
        if mutation {
            let m = self.mutations.get(statement).cloned().unwrap_or_default();
            let mut o = Obj::new();
            o.set("status", V::str(m.status.word()));
            if let Some(d) = m.data {
                o.set("data", d);
            }
            if let Some(e) = m.error {
                o.set("error", V::str(&e));
            }
            return V::obj(o);
        }
        match self.queries.get(statement) {
            Some(QueryState { data: Some(d), .. }) => d.clone(),
            Some(QueryState { prev: Some(p), .. }) => p.clone(),
            _ => defaults.clone(),
        }
    }

    /// Whether a Query has answered at all (what a Query reading it waits for).
    fn has_answer(&self, statement: &str) -> bool {
        self.queries
            .get(statement)
            .is_some_and(|q| q.data.is_some() || q.prev.is_some())
    }
}

/// An MCP tool result (`tools/call`'s result) as a card reads it, as lang-core's
/// extractToolResult does: an error's text as the error; else its structured content, else its
/// text parsed as JSON, else the text itself.
pub fn mcp_result(result: &serde_json::Value) -> Result<serde_json::Value, String> {
    use serde_json::Value as J;
    let text = || -> Option<String> {
        let parts: Vec<&str> = result
            .get("content")?
            .as_array()?
            .iter()
            .filter(|c| c.get("type").and_then(J::as_str) == Some("text"))
            .filter_map(|c| c.get("text").and_then(J::as_str))
            .collect();
        (!parts.is_empty()).then(|| parts.concat())
    };
    if result.get("isError").and_then(J::as_bool) == Some(true) {
        return Err(text().unwrap_or_else(|| "Unknown error".into()));
    }
    if let Some(s) = result.get("structuredContent").filter(|s| !s.is_null()) {
        return Ok(s.clone());
    }
    match text() {
        Some(t) => Ok(serde_json::from_str(&t).unwrap_or(J::String(t))),
        None => Ok(J::Null),
    }
}

/// The JSON of a value with every object's keys sorted: a call's key.
fn canonical(v: &serde_json::Value) -> String {
    use serde_json::Value as J;
    match v {
        J::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .iter()
                .map(|k| format!("{}:{}", J::String((*k).clone()), canonical(&m[*k])))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        J::Array(a) => format!(
            "[{}]",
            a.iter().map(canonical).collect::<Vec<_>>().join(",")
        ),
        other => other.to_string(),
    }
}

/// The Query and Mutation statements of a program, evaluated against its state and runtime.
pub(crate) struct Tools<'a> {
    pub statements: &'a [ToolStatement],
    pub runtime: &'a Runtime,
}

impl Tools<'_> {
    fn eval(&self, a: &Ast, state: &dyn Fn(&str) -> V, defaults: &HashMap<String, V>) -> V {
        let mut budget = Budget::new();
        let rt = |n: &str, m: bool| self.runtime.read(n, m, defaults.get(n).unwrap_or(&V::Null));
        let v = Eval::new(&mut budget, state).with_runtime(&rt).plain(a);
        if budget.failed.is_some() { V::Null } else { v }
    }

    /// Each Query's defaults (its third argument), evaluated once per drawing.
    pub fn defaults(&self, state: &dyn Fn(&str) -> V) -> HashMap<String, V> {
        let none = HashMap::new();
        self.statements
            .iter()
            .filter(|s| !s.mutation)
            .map(|s| {
                let v = s
                    .args
                    .get(2)
                    .map(|a| self.eval(a, state, &none))
                    .unwrap_or(V::Null);
                (s.id.to_string(), v)
            })
            .collect()
    }

    fn call(
        &self,
        s: &ToolStatement,
        state: &dyn Fn(&str) -> V,
        defaults: &HashMap<String, V>,
    ) -> Option<ToolCall> {
        let tool = match s.args.first().map(|a| self.eval(a, state, defaults)) {
            Some(V::Str(t)) if !t.is_empty() => t.to_string(),
            _ => return None,
        };
        let args = match s.args.get(1).map(|a| self.eval(a, state, defaults)) {
            Some(v @ V::Obj(_)) => to_serde(&v),
            _ => serde_json::json!({}),
        };
        let refresh = (!s.mutation)
            .then(|| {
                s.args
                    .get(3)
                    .map(|a| to_num(&self.eval(a, state, defaults)))
            })
            .flatten()
            .filter(|n| n.is_finite() && *n > 0.0);
        let key = format!("{tool}::{}", canonical(&args));
        Some(ToolCall {
            statement: s.id.to_string(),
            tool,
            args,
            refresh,
            key,
        })
    }

    /// The Queries' calls as the card stands. A Query whose arguments read another Query that
    /// hasn't answered yet waits for it (lang-core's waitFor).
    pub fn queries(&self, state: &dyn Fn(&str) -> V) -> Vec<ToolCall> {
        let defaults = self.defaults(state);
        self.statements
            .iter()
            .filter(|s| !s.mutation)
            .filter(|s| {
                let mut waits = false;
                for a in &s.args {
                    a.walk(&mut |n| {
                        if let Ast::RuntimeRef { n, mutation: false } = n
                            && **n != *s.id
                            && !self.runtime.has_answer(n)
                        {
                            waits = true;
                        }
                    });
                }
                !waits
            })
            .filter_map(|s| self.call(s, state, &defaults))
            .collect()
    }

    /// A Mutation's call, its arguments as they are now.
    pub fn mutation(&self, statement: &str, state: &dyn Fn(&str) -> V) -> Option<ToolCall> {
        let s = self
            .statements
            .iter()
            .find(|s| s.mutation && *s.id == *statement)?;
        let defaults = self.defaults(state);
        self.call(s, state, &defaults)
    }

    /// What a reference reads, for drawing.
    pub fn reader<'b>(&'b self, defaults: &'b HashMap<String, V>) -> impl Fn(&str, bool) -> V + 'b {
        move |n: &str, m: bool| self.runtime.read(n, m, defaults.get(n).unwrap_or(&V::Null))
    }
}
