//! Queries and Mutations: what a card asks its host to call, and how it reads the answers
//! (lang-core 1.1.0's queryManager and react-lang's @Run).

use super::*;
use serde_json::json;

/// Every text the card draws, in order.
fn texts(c: &Card) -> Vec<String> {
    fn walk(c: &Component, out: &mut Vec<String>) {
        match c {
            Component::Text { markdown, .. } => out.push(markdown.clone()),
            Component::Stack(f) | Component::Card(f) => {
                f.children.iter().for_each(|k| walk(k, out))
            }
            Component::Buttons(b) => out.extend(b.buttons.iter().map(|b| format!("[{}]", b.label))),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(&c.root, &mut out);
    out
}

fn buttons(c: &Card) -> Vec<Button> {
    fn walk(c: &Component, out: &mut Vec<Button>) {
        match c {
            Component::Stack(f) | Component::Card(f) => {
                f.children.iter().for_each(|k| walk(k, out))
            }
            Component::Buttons(b) => out.extend(b.buttons.iter().cloned()),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(&c.root, &mut out);
    out
}

const MAIL: &str = r#"root = Stack([count, first, status, actions])
$folder = "inbox"
inbox = Query("search", {folder: $folder, limit: 20}, {messages: [], total: 0})
count = TextContent("" + inbox.total)
first = TextContent("" + @First(inbox.messages).subject)
send = Mutation("send", {to: $to, folder: $folder})
status = TextContent("sent: " + send.status)
actions = Buttons([go, other])
go = Button("Send", Action([@Set($to, "a@example.com"), @Run(send), @Run(inbox), @Set($folder, "sent")]))
other = Button("Refresh", @Run(inbox))
"#;

#[test]
fn a_query_reads_its_defaults_until_it_answers() {
    let p = parse(MAIL).unwrap();
    let store = p.store();
    let mut rt = Runtime::default();
    assert!(p.has_tools());
    assert_eq!(
        texts(&p.render_with(&store, &rt).unwrap())[..3],
        ["0", "", "sent: idle"]
    );
    let wanted = p.queries(&store, &rt);
    assert_eq!(wanted.len(), 1, "a Mutation isn't called until it's run");
    assert_eq!(wanted[0].tool, "search");
    assert_eq!(wanted[0].args, json!({"folder": "inbox", "limit": 20}));
    let calls = rt.start(&wanted);
    assert_eq!(calls.len(), 1);
    assert!(
        rt.start(&wanted).is_empty(),
        "one call while it's on its way"
    );
    assert!(rt.loading());
    let answer = json!({"messages": [{"subject": "Hello"}], "total": 1});
    assert_eq!(
        rt.answered("inbox", &calls[0].key, Ok(answer)),
        (true, false)
    );
    assert_eq!(
        texts(&p.render_with(&store, &rt).unwrap())[..2],
        ["1", "Hello"]
    );
    assert!(
        rt.start(&p.queries(&store, &rt)).is_empty(),
        "answered, and nothing changed"
    );
}

#[test]
fn a_query_is_called_again_when_its_arguments_change() {
    let p = parse(MAIL).unwrap();
    let mut store = p.store();
    let mut rt = Runtime::default();
    let first = rt.start(&p.queries(&store, &rt)).remove(0);
    rt.answered("inbox", &first.key, Ok(json!({"messages": [], "total": 7})));
    store.set_var("$folder", json!("archive"));
    let next = rt.start(&p.queries(&store, &rt));
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].args["folder"], "archive");
    // While the new call is on its way, the last answer still reads.
    assert_eq!(texts(&p.render_with(&store, &rt).unwrap())[0], "7");
    // A late answer to the old call is dropped.
    assert_eq!(
        rt.answered("inbox", &first.key, Ok(json!({"total": 99}))),
        (false, false)
    );
    rt.answered(
        "inbox",
        &next[0].key,
        Ok(json!({"messages": [], "total": 2})),
    );
    assert_eq!(texts(&p.render_with(&store, &rt).unwrap())[0], "2");
}

#[test]
fn keys_ignore_the_order_arguments_were_written_in() {
    let a = parse(
        r#"root = Stack([TextContent("" + q.n)])
q = Query("t", {a: 1, b: {c: 2, d: 3}}, {n: 0})"#,
    )
    .unwrap();
    let b = parse(
        r#"root = Stack([TextContent("" + q.n)])
q = Query("t", {b: {d: 3, c: 2}, a: 1}, {n: 0})"#,
    )
    .unwrap();
    let rt = Runtime::default();
    assert_eq!(
        a.queries(&a.store(), &rt)[0].key,
        b.queries(&b.store(), &rt)[0].key
    );
}

#[test]
fn run_calls_a_mutation_and_the_rest_waits_for_it() {
    let p = parse(MAIL).unwrap();
    let mut store = p.store();
    let mut rt = Runtime::default();
    let c = p.render_with(&store, &rt).unwrap();
    let go = &buttons(&c)[0];
    let effects = p.act_with(&go.action, &go.label, None, &mut store, &rt);
    let [Effect::Mutate(m)] = &effects[..] else {
        panic!("{effects:?}")
    };
    let Mutate {
        call,
        then,
        words,
        form,
    } = &**m;
    // The @Set before it ran first, so the call carries it.
    assert_eq!(
        (call.tool.as_str(), &call.args),
        ("send", &json!({"to": "a@example.com", "folder": "inbox"}))
    );
    assert_eq!((words.as_str(), form), ("Send", &None));
    assert_eq!(
        store.var("$folder"),
        Some(json!("inbox")),
        "nothing after it ran yet"
    );
    assert!(rt.mutating("send"));
    assert!(
        !rt.mutating("send"),
        "a second press while it's on its way does nothing"
    );
    assert_eq!(
        texts(&p.render_with(&store, &rt).unwrap())[2],
        "sent: loading"
    );
    assert!(rt.mutated("send", Ok(json!({"id": "m1"}))));
    assert_eq!(rt.mutation("send"), MutationStatus::Success);
    let rest = p.act_with(then, words, None, &mut store, &rt);
    assert_eq!(rest, [Effect::Refresh("inbox".into())]);
    assert_eq!(store.var("$folder"), Some(json!("sent")));
    assert_eq!(
        texts(&p.render_with(&store, &rt).unwrap())[2],
        "sent: success"
    );
}

#[test]
fn a_failed_mutation_says_why_and_stops_the_press() {
    let p = parse(
        r#"root = Stack([TextContent(save.status == "error" ? "Failed: " + save.error : "ok")])
save = Mutation("save", {})"#,
    )
    .unwrap();
    let store = p.store();
    let mut rt = Runtime::default();
    assert!(rt.mutating("save"));
    assert!(!rt.mutated("save", Err("no permission".into())));
    assert_eq!(
        texts(&p.render_with(&store, &rt).unwrap()),
        ["Failed: no permission"]
    );
    // A press naming a Mutation the card doesn't have stops there.
    let mut action = Action::default_words();
    action.steps = vec![
        Step::Run {
            statement: "nope".into(),
            mutation: true,
        },
        Step::OpenUrl(Link::parse("https://example.com").unwrap()),
    ];
    let mut s = p.store();
    assert!(p.act_with(&action, "", None, &mut s, &rt).is_empty());
}

#[test]
fn a_query_that_reads_another_waits_for_its_answer() {
    let p = parse(
        r#"root = Stack([TextContent("" + body.text)])
list = Query("list", {}, {first: null})
body = Query("read", {id: list.first}, {text: "…"})"#,
    )
    .unwrap();
    let store = p.store();
    let mut rt = Runtime::default();
    let first = rt.start(&p.queries(&store, &rt));
    assert_eq!(
        first.iter().map(|c| c.tool.as_str()).collect::<Vec<_>>(),
        ["list"]
    );
    rt.answered("list", &first[0].key, Ok(json!({"first": "m7"})));
    let next = rt.start(&p.queries(&store, &rt));
    assert_eq!(next.len(), 1);
    assert_eq!(
        (next[0].tool.as_str(), &next[0].args),
        ("read", &json!({"id": "m7"}))
    );
}

#[test]
fn run_on_a_query_while_it_is_on_its_way_calls_once_more_after() {
    let p = parse(MAIL).unwrap();
    let store = p.store();
    let mut rt = Runtime::default();
    let wanted = p.queries(&store, &rt);
    let call = rt.start(&wanted).remove(0);
    assert!(rt.refresh(&wanted, "inbox").is_none());
    assert_eq!(rt.answered("inbox", &call.key, Ok(json!({}))), (true, true));
    assert!(rt.refresh(&wanted, "inbox").is_some());
    assert!(rt.refresh(&wanted, "nope").is_none());
}

#[test]
fn a_failed_query_keeps_its_last_answer_and_says_why() {
    let p = parse(MAIL).unwrap();
    let store = p.store();
    let mut rt = Runtime::default();
    let wanted = p.queries(&store, &rt);
    let call = rt.start(&wanted).remove(0);
    rt.answered("inbox", &call.key, Ok(json!({"messages": [], "total": 3})));
    let again = rt.refresh(&wanted, "inbox").unwrap();
    rt.answered("inbox", &again.key, Err("offline".into()));
    assert_eq!(texts(&p.render_with(&store, &rt).unwrap())[0], "3");
    assert_eq!(rt.errors(), [("inbox".to_string(), "offline".to_string())]);
    assert!(
        rt.start(&p.queries(&store, &rt)).is_empty(),
        "a failure isn't retried until something changes"
    );
}

#[test]
fn a_refresh_interval_is_read() {
    let p = parse(
        r#"root = Stack([TextContent("" + q.n)])
q = Query("t", {}, {n: 0}, 30)
r = Query("u", {}, {n: 0}, -1)"#,
    )
    .unwrap();
    let qs = p.queries(&p.store(), &Runtime::default());
    assert_eq!(
        qs.iter().map(|q| q.refresh).collect::<Vec<_>>(),
        [Some(30.0), None]
    );
}

#[test]
fn a_card_without_tools_reads_them_as_before() {
    let p = parse(r#"root = Stack([TextContent("hi")])"#).unwrap();
    assert!(!p.has_tools());
    assert!(p.queries(&p.store(), &Runtime::default()).is_empty());
}

#[test]
fn mcp_results_read_as_lang_core_reads_them() {
    assert_eq!(
        mcp_result(
            &json!({"content": [{"type": "text", "text": "x"}], "structuredContent": {"a": 1}})
        ),
        Ok(json!({"a": 1}))
    );
    assert_eq!(
        mcp_result(
            &json!({"content": [{"type": "text", "text": "{\"b\":"}, {"type": "text", "text": "2}"}]})
        ),
        Ok(json!({"b": 2}))
    );
    assert_eq!(
        mcp_result(&json!({"content": [{"type": "text", "text": "plain"}]})),
        Ok(json!("plain"))
    );
    assert_eq!(
        mcp_result(&json!({"content": [{"type": "text", "text": "denied"}], "isError": true})),
        Err("denied".into())
    );
    assert_eq!(mcp_result(&json!({"content": []})), Ok(json!(null)));
}

/// The README's example: a table of a Query's answer, a press that sends and reloads.
#[test]
fn the_readme_example_draws_its_answer_in_a_table() {
    let p = parse(
        r#"root = Stack([list, send])
$folder = "inbox"
inbox = Query("search", {folder: $folder}, {messages: []}, 60)
list = Table([Col("Subject", inbox.messages.subject)])
mail = Mutation("send", {to: $to})
send = Button("Send", Action([@Run(mail), @Run(inbox), @Set($to, "")]))
"#,
    )
    .unwrap();
    let store = p.store();
    let mut rt = Runtime::default();
    let calls = rt.start(&p.queries(&store, &rt));
    assert_eq!(calls[0].refresh, Some(60.));
    rt.answered(
        "inbox",
        &calls[0].key,
        Ok(json!({"messages": [{"subject": "One"}, {"subject": "Two"}]})),
    );
    let card = p.render_with(&store, &rt).unwrap();
    let Component::Stack(f) = &card.root else {
        panic!()
    };
    let Component::Table(t) = &f.children[0] else {
        panic!("{:?}", f.children[0])
    };
    assert_eq!(
        t.rows,
        [
            vec![Cell::Text("One".into())],
            vec![Cell::Text("Two".into())]
        ]
    );
}
