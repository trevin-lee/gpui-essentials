//! A code editor's layout ([`InputState::code`](super::InputState::code)): what keeps a long file
//! as quick to type into and scroll as a short one.
//!
//! - Where each line starts is kept as an index, made again only when the text changes, so a
//!   line's place is a search, not a walk through the text.
//! - Without soft wrap every line is one row, so a line's top is its number times the line
//!   height; with it, each line's rows are counted once for its text and the width, and kept.
//! - Only the lines in view are shaped and painted, each with its colours found by a search
//!   in the highlights. A line the caret, the pointer or the input method asks about between
//!   frames is shaped then, and kept until the text or the frame changes.
//! - The colours are worked out away from the window's thread, and meanwhile the ones there
//!   move with the text as it's edited (input.rs, `edited`).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash as _, Hasher as _};
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    Font, HighlightStyle, Hsla, Pixels, Point, SharedString, TextRun, UnderlineStyle,
    WindowTextSystem, WrappedLine, point, px,
};

#[cfg(test)]
thread_local! {
    /// How many lines a code editor has painted: only those in view should be.
    pub(super) static PAINTED: Cell<usize> = const { Cell::new(0) };
}

/// Where each line of a text starts, for the text at a version.
#[derive(Default)]
pub(super) struct Lines {
    pub version: u64,
    /// The first line's is 0; one more per line break.
    pub starts: Vec<usize>,
    /// The most columns a line takes (a tab as four), for the text's width without shaping it.
    pub longest: usize,
}

impl Lines {
    pub fn build(text: &str, version: u64) -> Self {
        let mut starts = Vec::with_capacity(text.len() / 32 + 1);
        starts.push(0);
        let mut longest = 0;
        let mut at = 0;
        for line in text.split('\n') {
            if at > 0 {
                starts.push(at);
            }
            let cols = if line.is_ascii() {
                line.len() + line.bytes().filter(|b| *b == b'\t').count() * 3
            } else {
                line.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum()
            };
            longest = longest.max(cols);
            at += line.len() + 1;
        }
        Self {
            version,
            starts,
            longest,
        }
    }

    pub fn count(&self) -> usize {
        self.starts.len()
    }

    /// The line `offset` is on.
    pub fn line_of(&self, offset: usize) -> usize {
        self.starts
            .partition_point(|s| *s <= offset)
            .saturating_sub(1)
    }

    /// Line `i`'s text, without its line break.
    pub fn range(&self, i: usize, len: usize) -> Range<usize> {
        let start = self.starts.get(i).copied().unwrap_or(len).min(len);
        let end = self
            .starts
            .get(i + 1)
            .map_or(len, |s| s.saturating_sub(1))
            .max(start);
        start..end
    }
}

/// How the last frame laid the text out: enough to shape a line between frames.
#[derive(Clone)]
pub(super) struct Shaper {
    pub ts: Rc<WindowTextSystem>,
    pub font: Font,
    pub size: Pixels,
    pub color: Hsla,
    /// A column's width in the font.
    pub advance: Pixels,
    /// The width lines wrap at, with soft wrap on.
    pub wrap: Option<Pixels>,
}

/// A code editor's layout, beside the text.
#[derive(Default)]
pub(super) struct CodeLayout {
    pub lines: RefCell<Lines>,
    pub shaper: Option<Shaper>,
    /// With soft wrap: the rows before each line (one more entry than lines), for the text's
    /// version and the width.
    pub tops: Vec<usize>,
    pub tops_for: Option<(u64, Pixels)>,
    /// Each line's rows by its text, at `rows_width`: a line edited is counted again, the
    /// others aren't.
    pub rows: HashMap<u64, usize>,
    pub rows_width: Option<Pixels>,
    /// Lines shaped since the frame began, by number, for the text's version.
    pub shaped: RefCell<HashMap<usize, Rc<WrappedLine>>>,
    pub shaped_for: Cell<u64>,
    /// The widest line shaped for this version, past what the columns say.
    pub widest: Cell<Pixels>,
}

/// A line's text's hash, for its rows.
fn line_hash(text: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// Moves highlighted ranges with an edit: `old` bytes at `start` became `new` bytes. Ranges
/// before it stay, those after it move, one it's inside grows or shrinks with it, and one it
/// cuts across goes (worked out again soon).
pub(super) fn shift(spans: &mut crate::text::Highlights, start: usize, old: usize, new: usize) {
    let end = start + old;
    spans.retain_mut(|(r, _)| {
        if r.end <= start {
            true
        } else if r.start >= end {
            r.start = r.start - old + new;
            r.end = r.end - old + new;
            true
        } else if r.start <= start && end <= r.end {
            r.end = r.end - old + new;
            r.start < r.end
        } else {
            false
        }
    });
}

/// Highlights a host gave, as can be drawn: in order, apart, inside the text and on characters'
/// edges (a host's highlighter isn't trusted to be).
pub(super) fn sanitize_spans(
    spans: crate::text::Highlights,
    text: &str,
) -> crate::text::Highlights {
    let mut at = 0;
    spans
        .into_iter()
        .filter(|(r, _)| {
            let ok = r.start >= at
                && r.start < r.end
                && r.end <= text.len()
                && text.is_char_boundary(r.start)
                && text.is_char_boundary(r.end);
            if ok {
                at = r.end;
            }
            ok
        })
        .collect()
}

/// Line `range`'s runs: its highlights found by search, the rest in `color`, and the part being
/// composed underlined.
pub(super) fn line_runs(
    text: &str,
    range: Range<usize>,
    spans: &[(Range<usize>, HighlightStyle)],
    marked: Option<Range<usize>>,
    color: Hsla,
    font: &Font,
) -> Vec<TextRun> {
    let (s, e) = (range.start, range.end);
    let run = |len: usize, style: Option<HighlightStyle>, underline: bool| {
        let mut f = font.clone();
        if let Some(st) = style {
            if let Some(w) = st.font_weight {
                f.weight = w;
            }
            if let Some(i) = st.font_style {
                f.style = i;
            }
        }
        TextRun {
            len,
            font: f,
            color: style.and_then(|st| st.color).unwrap_or(color),
            background_color: None,
            underline: underline.then_some(UnderlineStyle {
                color: Some(color),
                thickness: px(1.),
                wavy: false,
            }),
            strikethrough: None,
        }
    };
    let first = spans.partition_point(|(r, _)| r.end <= s);
    let mut cuts = vec![s, e];
    let mut mine: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for (r, st) in &spans[first..] {
        if r.start >= e {
            break;
        }
        let (a, b) = (r.start.max(s), r.end.min(e));
        if a < b && text.is_char_boundary(a) && text.is_char_boundary(b) {
            cuts.extend([a, b]);
            mine.push((a..b, *st));
        }
    }
    let marked = marked
        .map(|m| m.start.max(s)..m.end.min(e))
        .filter(|m| m.start < m.end);
    if let Some(m) = &marked {
        cuts.extend([m.start, m.end]);
    }
    cuts.retain(|c| *c >= s && *c <= e && text.is_char_boundary(*c));
    cuts.sort_unstable();
    cuts.dedup();
    let mut runs = Vec::with_capacity(cuts.len());
    let mut span = mine.iter().peekable();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        while span.peek().is_some_and(|(r, _)| r.end <= a) {
            span.next();
        }
        let style = span
            .peek()
            .filter(|(r, _)| r.start <= a && b <= r.end)
            .map(|(_, st)| *st);
        let under = marked.as_ref().is_some_and(|m| m.start <= a && b <= m.end);
        runs.push(run(b - a, style, under));
    }
    runs
}

impl CodeLayout {
    /// The line index, made again if the text changed since.
    pub fn lines(&self, text: &str, version: u64) -> std::cell::Ref<'_, Lines> {
        if self.lines.borrow().version != version || self.lines.borrow().starts.is_empty() {
            *self.lines.borrow_mut() = Lines::build(text, version);
        }
        self.lines.borrow()
    }

    /// The rows before line `i` (its first row).
    pub fn top(&self, i: usize) -> usize {
        if self.tops.is_empty() {
            i
        } else {
            self.tops
                .get(i)
                .copied()
                .unwrap_or(*self.tops.last().unwrap_or(&0))
        }
    }

    /// How many rows the text takes.
    pub fn total_rows(&self, lines: usize) -> usize {
        if self.tops.is_empty() {
            lines
        } else {
            self.tops.last().copied().unwrap_or(lines)
        }
    }

    /// The line on `row`.
    pub fn line_at_row(&self, row: usize, lines: usize) -> usize {
        if self.tops.is_empty() {
            row.min(lines.saturating_sub(1))
        } else {
            self.tops
                .partition_point(|t| *t <= row)
                .saturating_sub(1)
                .min(lines.saturating_sub(1))
        }
    }

    /// Counts every line's rows at the wrap width (soft wrap), each line's from what was counted
    /// for its text before when it can.
    pub fn count_rows(&mut self, text: &str, version: u64) {
        let Some(sh) = self.shaper.clone() else {
            self.tops.clear();
            return;
        };
        let Some(width) = sh.wrap else {
            self.tops.clear();
            self.tops_for = None;
            return;
        };
        if self.tops_for == Some((version, width)) {
            return;
        }
        if self.rows_width != Some(width) {
            self.rows.clear();
            self.rows_width = Some(width);
        }
        drop(self.lines(text, version));
        let lines = self.lines.borrow();
        let n = lines.count();
        let mut tops = Vec::with_capacity(n + 1);
        let mut total = 0;
        for i in 0..n {
            tops.push(total);
            let line = &text[lines.range(i, text.len())];
            let tabs = line.bytes().filter(|b| *b == b'\t').count();
            let rows =
                if line.is_ascii() && sh.advance * (line.len() + tabs * 7) as f32 <= width * 0.98 {
                    // Short enough that it can't wrap.
                    1
                } else {
                    let h = line_hash(line);
                    match self.rows.get(&h) {
                        Some(r) => *r,
                        None => {
                            let run = TextRun {
                                len: line.len(),
                                font: sh.font.clone(),
                                color: sh.color,
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            };
                            let r = sh
                                .ts
                                .shape_text(
                                    SharedString::from(line.to_string()),
                                    sh.size,
                                    &[run],
                                    Some(width),
                                    None,
                                )
                                .ok()
                                .and_then(|mut v| v.pop())
                                .map_or(1, |l| l.wrap_boundaries().len() + 1);
                            self.rows.insert(h, r);
                            r
                        }
                    }
                };
            total += rows;
        }
        tops.push(total);
        drop(lines);
        self.tops = tops;
        self.tops_for = Some((version, width));
    }

    /// Line `i` shaped in its colours: from this frame's, or shaped now.
    pub fn shaped(
        &self,
        i: usize,
        text: &str,
        version: u64,
        spans: &[(Range<usize>, HighlightStyle)],
        marked: Option<Range<usize>>,
    ) -> Option<Rc<WrappedLine>> {
        if self.shaped_for.get() != version {
            self.shaped.borrow_mut().clear();
            self.shaped_for.set(version);
            self.widest.set(px(0.));
        }
        if let Some(l) = self.shaped.borrow().get(&i) {
            return Some(l.clone());
        }
        let sh = self.shaper.as_ref()?;
        let range = {
            let lines = self.lines(text, version);
            if i >= lines.count() {
                return None;
            }
            lines.range(i, text.len())
        };
        let mut runs = line_runs(text, range.clone(), spans, marked, sh.color, &sh.font);
        crate::text::italic::italic_runs(&mut runs, &sh.ts);
        let line = sh
            .ts
            .shape_text(
                SharedString::from(text[range].to_string()),
                sh.size,
                &runs,
                sh.wrap,
                None,
            )
            .ok()?
            .pop()
            .map(Rc::new)?;
        if sh.wrap.is_none() {
            self.widest.set(self.widest.get().max(line.width()));
        }
        self.shaped.borrow_mut().insert(i, line.clone());
        Some(line)
    }

    /// Forgets the lines shaped: the frame, the colours or the look changed.
    pub fn forget_shaped(&self) {
        self.shaped.borrow_mut().clear();
    }

    /// The text's width without wrapping: its longest line's columns, or a line shaped wider.
    pub fn width(&self) -> Pixels {
        let Some(sh) = &self.shaper else {
            return px(0.);
        };
        if sh.wrap.is_some() {
            return px(0.);
        }
        (sh.advance * self.lines.borrow().longest as f32).max(self.widest.get())
    }
}

/// Where a point falls in a line laid out at `top` (its first row's y).
pub(super) fn local(p: Point<Pixels>, top: Pixels, rows: usize, lh: Pixels) -> Point<Pixels> {
    let h = lh * rows.max(1) as f32;
    point(p.x.max(px(0.)), (p.y - top).clamp(px(0.), h - px(0.01)))
}

impl super::InputState {
    /// Whether the text is laid out as a code editor's (this module's way): a code editor's
    /// that isn't masked.
    pub(super) fn code_laid(&self) -> bool {
        self.code && !self.masked
    }

    /// The highlights to draw, once they've been worked out.
    fn spans(&self) -> &[(Range<usize>, HighlightStyle)] {
        match (&self.highlighter, &self.highlights) {
            (Some(_), Some(h)) => h,
            _ => &[],
        }
    }

    /// Line `i`, shaped.
    pub(super) fn code_line(&self, i: usize) -> Option<Rc<WrappedLine>> {
        self.code_layout.shaped(
            i,
            &self.text,
            self.version,
            self.spans(),
            self.marked.clone(),
        )
    }

    /// How many rows line `i` takes.
    fn rows_of(&self, i: usize) -> usize {
        if self.code_layout.tops.is_empty() {
            1
        } else {
            self.code_layout
                .top(i + 1)
                .saturating_sub(self.code_layout.top(i))
                .max(1)
        }
    }

    /// Where `offset` is, from the text's top left.
    pub(super) fn code_position_for(&self, offset: usize) -> Option<Point<Pixels>> {
        let lh = self.layout.line_height;
        let offset = offset.min(self.text.len());
        let (i, start) = {
            let lines = self.code_layout.lines(&self.text, self.version);
            let i = lines.line_of(offset);
            (i, lines.starts[i])
        };
        let top = lh * self.code_layout.top(i) as f32;
        let Some(line) = self.code_line(i) else {
            return Some(point(px(0.), top));
        };
        let p = line.position_for_index((offset - start).min(line.len()), lh)?;
        Some(point(p.x, top + p.y))
    }

    /// The offset nearest `p`, from the text's top left.
    pub(super) fn code_index_for(&self, p: Point<Pixels>) -> Option<usize> {
        let lh = self.layout.line_height;
        if lh <= px(0.) {
            return Some(0);
        }
        let n = self.code_layout.lines(&self.text, self.version).count();
        let row = (p.y / lh).floor().max(0.) as usize;
        let i = self.code_layout.line_at_row(row, n);
        let start = self.code_layout.lines(&self.text, self.version).starts[i];
        let top = lh * self.code_layout.top(i) as f32;
        let Some(line) = self.code_line(i) else {
            return Some(start);
        };
        let at = match line.closest_index_for_position(local(p, top, self.rows_of(i), lh), lh) {
            Ok(i) | Err(i) => i,
        };
        Some((start + at).min(self.text.len()))
    }
}

impl super::TextBox {
    /// A code editor's prepaint: its layout brought up to date, then only the lines in view
    /// shaped, with their numbers, the matches, the selection and the caret on them.
    pub(super) fn prepaint_code(
        &mut self,
        all: gpui::Bounds<Pixels>,
        bounds: gpui::Bounds<Pixels>,
        gutter: bool,
        window: &mut gpui::Window,
        cx: &mut gpui::App,
    ) -> super::Prepaint {
        use crate::theme::ActiveTheme as _;
        use gpui::{Bounds, size};
        let theme = cx.theme().clone();
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let lh = window.line_height();
        let focused = self.state.read(cx).focus.is_focused(window);
        let advance = window
            .text_system()
            .shape_line(
                "0".into(),
                font_size,
                &[TextRun {
                    len: 1,
                    font: style.font(),
                    color: style.color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            )
            .width;
        let ts = window.text_system().clone();
        self.state.update(cx, |s, cx| {
            s.request_highlight(cx);
            let wrap = s
                .soft_wrap
                .then(|| (bounds.size.width - super::CARET_ROOM).max(advance * 8.));
            let shaper = Shaper {
                ts,
                font: style.font(),
                size: font_size,
                color: style.color,
                advance,
                wrap,
            };
            let changed = s.code_layout.shaper.as_ref().is_none_or(|o| {
                o.font != shaper.font || o.size != shaper.size || o.color != shaper.color
            });
            if changed {
                s.code_layout.rows.clear();
                s.code_layout.rows_width = None;
                s.code_layout.tops_for = None;
            }
            s.code_layout.shaper = Some(shaper);
            // Shaped again each frame: GPUI keeps the last frame's layouts, so what's
            // unchanged is found, not shaped.
            s.code_layout.forget_shaped();
            s.code_layout.count_rows(&s.text, s.version);
            s.layout.lines.clear();
            s.layout.line_height = lh;
            s.layout.bounds = bounds;
            s.layout.dx = px(0.);
            let now = (s.selected.clone(), s.text.len(), bounds.size);
            if s.followed.as_ref() != Some(&now) || s.center {
                s.scroll_to_cursor();
                s.followed = Some(now);
            } else {
                s.keep_scroll_inside();
            }
        });
        let s = self.state.read(cx);
        let origin = bounds.origin - s.scroll;
        let seen = window.content_mask().bounds.intersect(&all);
        let n = s.code_layout.lines(&s.text, s.version).count();
        // The rows in view, and the lines on them.
        let first_row = ((seen.top() - origin.y) / lh).floor().max(0.) as usize;
        let last_row = ((seen.bottom() - origin.y) / lh).ceil().max(0.) as usize;
        let first = s.code_layout.line_at_row(first_row, n);
        let mut painted = Vec::new();
        let mut shown_lines = Vec::new();
        let mut i = first;
        while i < n && s.code_layout.top(i) <= last_row && seen.size.height > px(0.) {
            if let Some(line) = s.code_line(i) {
                let at = origin + point(px(0.), lh * s.code_layout.top(i) as f32);
                #[cfg(test)]
                PAINTED.with(|n| n.set(n.get() + 1));
                shown_lines.push((i, at, line.width()));
                painted.push((at, line));
            }
            i += 1;
        }
        let (from, to) = {
            let lines = s.code_layout.lines(&s.text, s.version);
            match (shown_lines.first(), shown_lines.last()) {
                (Some(a), Some(b)) => (
                    lines.range(a.0, s.text.len()).start,
                    lines.range(b.0, s.text.len()).end,
                ),
                _ => (0, 0),
            }
        };
        let caret_line = s
            .code_layout
            .lines(&s.text, s.version)
            .line_of(s.cursor().min(s.text.len()));
        let error_line = s.error_line();
        // The find bar's matches on the lines in view.
        let mut matches = Vec::new();
        if let Some(f) = s
            .find
            .as_ref()
            .filter(|f| f.open && f.for_version == s.version)
        {
            let k = f.matches.partition_point(|r| r.end < from);
            for r in f.matches[k..].iter().take_while(|r| r.start <= to) {
                if *r == s.selected {
                    continue;
                }
                if let (Some(a), Some(b)) = (s.position_for(r.start), s.position_for(r.end))
                    && (a.y - b.y).abs() < px(0.5)
                {
                    matches.push(Bounds::from_corners(
                        origin + point(a.x, a.y),
                        origin + point(b.x, a.y + lh),
                    ));
                }
            }
        }
        // The line marked wrong, if it's in view: a band across it, and its message a little
        // after its text, drawn but not laid out.
        let error = error_line.as_ref().and_then(|(line, message)| {
            let (_, at, width) = shown_lines.iter().find(|(i, _, _)| i == line)?;
            let band = Bounds::new(point(bounds.left(), at.y), size(bounds.size.width, lh));
            let gap = gpui::rems(24. / 15.).to_pixels(window.rem_size());
            let text = message.to_string();
            let shaped = window.text_system().shape_line(
                text.clone().into(),
                font_size,
                &[TextRun {
                    len: text.len(),
                    font: style.font(),
                    color: theme.destructive,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            );
            Some((band, point(at.x + *width + gap, at.y), shaped))
        });
        let numbers = if gutter {
            let muted = theme.muted_foreground;
            let wrong = error_line.as_ref().map(|(l, _)| *l);
            let pad = gpui::rems(8. / 15.).to_pixels(window.rem_size());
            shown_lines
                .iter()
                .map(|(i, at, _)| {
                    let n = (i + 1).to_string();
                    let on = *i == caret_line;
                    let shaped = window.text_system().shape_line(
                        n.clone().into(),
                        font_size,
                        &[TextRun {
                            len: n.len(),
                            font: style.font(),
                            color: if wrong == Some(*i) {
                                theme.destructive
                            } else if on {
                                style.color
                            } else {
                                muted
                            },
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }],
                        None,
                    );
                    // Right-aligned, a little before the text.
                    let x = bounds.left() - pad - shaped.width;
                    (point(x, at.y), shaped, on)
                })
                .collect()
        } else {
            Vec::new()
        };
        // The selection: a band per row it covers, of the rows in view.
        let mut selection = Vec::new();
        if !s.selected.is_empty() && !s.text.is_empty() {
            let (a, b) = (
                s.position_for(s.selected.start),
                s.position_for(s.selected.end),
            );
            if let (Some(a), Some(b)) = (a, b) {
                let right = bounds.size.width.max(px(4.)) + s.scroll.x;
                let top = lh * first_row as f32;
                let skip = ((top - a.y) / lh).floor().max(0.);
                let mut row = a.y + lh * skip;
                let bottom = lh * (last_row + 1) as f32;
                while row <= b.y + px(0.5) && row <= bottom {
                    let x0 = if (row - a.y).abs() < px(0.5) {
                        a.x
                    } else {
                        px(0.)
                    };
                    let x1 = if (row - b.y).abs() < px(0.5) {
                        b.x
                    } else {
                        right
                    };
                    if x1 > x0 {
                        selection.push(Bounds::from_corners(
                            origin + point(x0, row),
                            origin + point(x1, row + lh),
                        ));
                    }
                    row += lh;
                }
            }
        }
        // The caret's line, while nothing's selected: a band across the editor.
        let current = s.selected.is_empty().then(|| {
            let top = lh * s.code_layout.top(caret_line) as f32;
            Bounds::new(
                point(all.left(), origin.y + top),
                size(all.size.width, lh * s.rows_of(caret_line) as f32),
            )
        });
        let caret = (focused && s.selected.is_empty())
            .then(|| s.position_for(s.cursor()))
            .flatten()
            .map(|p| Bounds::new(origin + p, size(px(1.5), lh)));
        super::Prepaint {
            origins: Vec::new(),
            shown: 0..0,
            text_bounds: bounds,
            numbers,
            error,
            matches,
            selection,
            caret,
            painted,
            current,
        }
    }
}
