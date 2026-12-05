//! Text input: one line ([`InputState::new`]) or many ([`InputState::textarea`]), drawn by
//! [`Input`].
//!
//! Text comes in through GPUI's platform input handler, so the macOS and iOS input methods
//! (Japanese, Chinese, accents held down, dictation, the character palette) and secure entry
//! work as they do everywhere else. Selection, the clipboard, undo and the usual macOS keys are
//! the crate's. The caret doesn't blink: a blinking caret redraws twice a second for as long as
//! a field has the focus, and nothing here redraws while nothing changes.

use std::ops::Range;

use gpui::{
    App, AppContext as _, Autocapitalize, AvailableSpace, Bounds, ClipboardItem, Context,
    CursorStyle, DispatchPhase, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, Hsla,
    InspectorElementId, InteractiveElement as _, IntoElement, KeyBinding, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point,
    Refineable as _, RenderOnce, Role, ScrollEvent, ShapedLine, SharedString,
    StatefulInteractiveElement as _, Style, StyleRefinement, Styled, Subscription, Task, TextAlign,
    TextInputAction, TextInputConfiguration, TextRun, UTF16Selection, UnderlineStyle, Window,
    WrappedLine, actions, div, fill, point, prelude::FluentBuilder as _, px, relative, rems, size,
};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::press::focus_ring;
use crate::theme::ActiveTheme as _;

actions!(
    gpui_core_input,
    [
        Backspace,
        Delete,
        DeleteWordLeft,
        DeleteWordRight,
        DeleteToLineStart,
        DeleteToLineEnd,
        Left,
        Right,
        Up,
        Down,
        WordLeft,
        WordRight,
        LineStart,
        LineEnd,
        DocStart,
        DocEnd,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectWordLeft,
        SelectWordRight,
        SelectLineStart,
        SelectLineEnd,
        SelectDocStart,
        SelectDocEnd,
        SelectAll,
        Copy,
        Cut,
        Paste,
        Undo,
        Redo,
        /// Enter: a new line in a textarea, otherwise [`InputEvent::PressEnter`].
        Enter,
        /// Shift-Enter: always a new line in a textarea.
        NewLine,
        ShowCharacterPalette,
        /// Tab in a code editor: two spaces, or every selected line moved in.
        Indent,
        /// Shift-Tab in a code editor: the line, or every selected line, moved out.
        Outdent,
        /// ⌘F in a code editor: its find bar, the query selected.
        FindOpen,
        /// ⌘G (or Enter in the find bar): the next match.
        FindNext,
        /// ⌘⇧G (or Shift-Enter in the find bar): the match before.
        FindPrevious,
        /// Escape in the find bar: closes it, and the keyboard goes back to the text.
        FindClose,
        /// ⌥⌘F in a code editor: the find bar with its replace row.
        FindReplace,
        /// ⌥⌘Enter in the find bar: every match replaced, as one step to undo.
        ReplaceAll,
        /// ⌃G in a code editor: the go-to-line bar (`12`, or `12:5` for a column too).
        GoToLine,
        /// ⌘/ in a code editor: every selected line commented, or uncommented when all are.
        ToggleComment,
        /// ⌥Z in a code editor: long lines wrap at the editor's width, or scroll sideways.
        ToggleSoftWrap,
    ]
);

mod code;

/// The find bar's context.
const FIND_CONTEXT: &str = "GpuiCoreFind";
/// The go-to-line bar's context.
const GOTO_CONTEXT: &str = "GpuiCoreGoTo";

/// The most matches a find marks.
const MAX_MATCHES: usize = 10_000;

/// A code editor's find bar: its field, its replace row's, and the matches for what's typed
/// in the first.
struct Find {
    query: Entity<InputState>,
    replace: Entity<InputState>,
    open: bool,
    /// The replace row shows (⌥⌘F).
    replacing: bool,
    matches: Vec<Range<usize>>,
    /// The text's version and the query the matches were found for.
    for_version: u64,
    for_query: String,
    _events: [Subscription; 2],
}

/// The find bar as it's drawn: its field, the current match's place and how many, and its
/// replace row's field while that shows.
type FindBar = (
    Entity<InputState>,
    Option<usize>,
    usize,
    Option<Entity<InputState>>,
);

/// A code editor's go-to-line bar, while it's open.
struct GoTo {
    field: Entity<InputState>,
    _events: Subscription,
}

/// A text edit, for the colours to follow until they're worked out again: `old` bytes at
/// `start` became `new` bytes.
#[derive(Clone, Copy, Debug)]
struct Edit {
    start: usize,
    old: usize,
    new: usize,
}

const CONTEXT: &str = "GpuiCoreInput";
/// A code editor's context: the field's, and `code`.
const CODE_CONTEXT: &str = "GpuiCoreInput code";
const IN_CODE: &str = "GpuiCoreInput && code";

/// What Tab puts in a code editor, and Shift-Tab takes out, unless the host says otherwise
/// ([`InputState::set_indent`]).
const INDENT: &str = "  ";

/// Asks for the on-screen keyboard, on every press in a field whether it has the focus or not.
/// A platform raises its keyboard when a field takes the focus, so a tap on the field that
/// already has it, after the keyboard was swiped away, would otherwise raise nothing. Where
/// there's no on-screen keyboard (a desktop, a pointer on the web), the platform does nothing.
fn request_keyboard(window: &Window) {
    #[cfg(test)]
    tests::KEYBOARD_REQUESTS.with(|n| n.set(n.get() + 1));
    window.request_virtual_keyboard();
}

pub(crate) fn init(cx: &mut App) {
    let c = Some(CONTEXT);
    // The platform's command key: ⌘ on macOS and iOS (a hardware keyboard), Ctrl elsewhere;
    // and its word key: ⌥, or Ctrl.
    macro_rules! cmd {
        ($rest:literal) => {
            if cfg!(any(target_os = "macos", target_os = "ios")) {
                concat!("cmd-", $rest)
            } else {
                concat!("ctrl-", $rest)
            }
        };
    }
    macro_rules! alt {
        ($rest:literal) => {
            if cfg!(any(target_os = "macos", target_os = "ios")) {
                concat!("alt-", $rest)
            } else {
                concat!("ctrl-", $rest)
            }
        };
    }
    macro_rules! b {
        ($keys:expr, $action:expr) => {
            KeyBinding::new($keys, $action, c)
        };
    }
    let mut bindings = vec![
        b!("backspace", Backspace),
        b!("shift-backspace", Backspace),
        b!("delete", Delete),
        b!(alt!("backspace"), DeleteWordLeft),
        b!(alt!("delete"), DeleteWordRight),
        b!(cmd!("backspace"), DeleteToLineStart),
        b!("left", Left),
        b!("right", Right),
        b!("up", Up),
        b!("down", Down),
        b!(alt!("left"), WordLeft),
        b!(alt!("right"), WordRight),
        b!(cmd!("left"), LineStart),
        b!(cmd!("right"), LineEnd),
        b!("home", LineStart),
        b!("end", LineEnd),
        b!(cmd!("up"), DocStart),
        b!(cmd!("down"), DocEnd),
        b!("shift-left", SelectLeft),
        b!("shift-right", SelectRight),
        b!("shift-up", SelectUp),
        b!("shift-down", SelectDown),
        b!(alt!("shift-left"), SelectWordLeft),
        b!(alt!("shift-right"), SelectWordRight),
        b!(cmd!("shift-left"), SelectLineStart),
        b!(cmd!("shift-right"), SelectLineEnd),
        b!("shift-home", SelectLineStart),
        b!("shift-end", SelectLineEnd),
        b!(cmd!("shift-up"), SelectDocStart),
        b!(cmd!("shift-down"), SelectDocEnd),
        b!(cmd!("a"), SelectAll),
        b!(cmd!("c"), Copy),
        b!(cmd!("x"), Cut),
        b!(cmd!("v"), Paste),
        b!(cmd!("z"), Undo),
        b!(cmd!("shift-z"), Redo),
        b!("enter", Enter),
        b!("shift-enter", NewLine),
    ];
    if cfg!(any(target_os = "macos", target_os = "ios")) {
        // The Emacs keys every Cocoa text field takes.
        bindings.extend([
            b!("ctrl-a", LineStart),
            b!("ctrl-e", LineEnd),
            b!("ctrl-b", Left),
            b!("ctrl-f", Right),
            b!("ctrl-p", Up),
            b!("ctrl-n", Down),
            b!("ctrl-h", Backspace),
            b!("ctrl-d", Delete),
            b!("ctrl-k", DeleteToLineEnd),
            b!("ctrl-cmd-space", ShowCharacterPalette),
        ]);
    } else {
        bindings.push(b!("ctrl-y", Redo));
    }
    cx.bind_keys(bindings);
    // In a code editor Tab indents, so Ctrl-Tab is how the keyboard moves on: it's never kept.
    let code = Some(IN_CODE);
    cx.bind_keys([
        KeyBinding::new("tab", Indent, code),
        KeyBinding::new("shift-tab", Outdent, code),
        KeyBinding::new("ctrl-tab", crate::FocusNext, code),
        KeyBinding::new("ctrl-shift-tab", crate::FocusPrev, code),
        KeyBinding::new(cmd!("f"), FindOpen, code),
        KeyBinding::new(cmd!("g"), FindNext, code),
        KeyBinding::new(cmd!("shift-g"), FindPrevious, code),
        KeyBinding::new(cmd!("alt-f"), FindReplace, code),
        // ⌃G on Apple's; elsewhere Ctrl-G is the next match, as above.
        KeyBinding::new(
            if cfg!(any(target_os = "macos", target_os = "ios")) {
                "ctrl-g"
            } else {
                "ctrl-alt-g"
            },
            GoToLine,
            code,
        ),
        KeyBinding::new(cmd!("/"), ToggleComment, code),
        KeyBinding::new("alt-z", ToggleSoftWrap, code),
        KeyBinding::new("escape", FindClose, Some(FIND_CONTEXT)),
        KeyBinding::new(cmd!("alt-enter"), ReplaceAll, Some(FIND_CONTEXT)),
        KeyBinding::new("escape", FindClose, Some(GOTO_CONTEXT)),
    ]);
}

/// What a field tells its host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputEvent {
    /// The text changed (typing, pasting, an input method, undo).
    Change,
    /// Enter in a one-line field, or in a textarea that submits on Enter. `secondary` when Shift
    /// was held (a one-line field only).
    PressEnter {
        secondary: bool,
    },
    Focus,
    Blur,
}

#[derive(Clone)]
struct Snapshot {
    text: String,
    selected: Range<usize>,
}

/// Room past a one-line field's text for the caret.
const CARET_ROOM: Pixels = px(2.);

/// The text a typing run started from, so one undo takes back the whole run.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EditKind {
    Typing,
    Other,
}

/// The layout of the last draw, for the pointer, the input method and the arrows.
#[derive(Default)]
struct Layout {
    /// One shaped (and wrapped) line per line of the shown text, with where it starts in it.
    lines: Vec<(usize, WrappedLine)>,
    line_height: Pixels,
    /// The text area's bounds on screen.
    bounds: Bounds<Pixels>,
    /// How far a one-line field's text is moved right by its alignment.
    dx: Pixels,
}

/// A text field's text, selection and settings. Make it an entity, draw it with [`Input`], and
/// subscribe to its [`InputEvent`]s.
pub struct InputState {
    focus: FocusHandle,
    text: String,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    placeholder: SharedString,
    masked: bool,
    multiline: bool,
    /// A code editor: lines that don't wrap, in the monospace font, Tab indenting.
    code: bool,
    /// Counts the text's changes: what's worked out from the text (the line index, the
    /// matches, the colours) says which text it's for by this.
    version: u64,
    /// Nothing typed, pasted, cut or undone changes the text (a code editor's file that can't
    /// be saved); it can still be selected, copied and searched.
    read_only: bool,
    /// A code editor's long lines wrap at its width instead of scrolling sideways.
    soft_wrap: bool,
    /// What starts a line comment in the code's language (⌘/).
    line_comment: Option<SharedString>,
    /// What Tab puts in a code editor and Shift-Tab takes out.
    indent: SharedString,
    /// The line marked wrong (from 0), its message, and the text's version it was marked for:
    /// shown while the text is that.
    error: Option<(usize, SharedString, u64)>,
    /// What colours the text as code, and the language.
    highlighter: Option<(crate::text::HighlightFn, SharedString)>,
    /// The colours, for the text as it is now: worked out away from the window's thread, and
    /// moved with each edit until they're worked out again.
    highlights: Option<crate::text::Highlights>,
    /// The text's version the colours were last worked out for.
    highlighted: Option<u64>,
    /// The colours being worked out, and the edits since they were asked for, for them to
    /// follow once they come.
    highlighting: Option<Task<()>>,
    pending_edits: Vec<Edit>,
    /// A code editor's find bar, once it's been opened.
    find: Option<Find>,
    /// A code editor's go-to-line bar, while it's open.
    goto: Option<GoTo>,
    /// The caret's line is put in the middle of the view at the next draw (go to line).
    center: bool,
    /// A code editor's lines, laid out (input/code.rs).
    code_layout: code::CodeLayout,
    rows: (usize, usize),
    submit_on_enter: bool,
    /// What the platform keyboard is told, over what the field works out for itself.
    keyboard: Option<TextInputConfiguration>,
    /// The most characters typing and pasting can make it.
    max_chars: Option<usize>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last_edit: Option<EditKind>,
    /// Where the arrows keep to going up and down: the x the caret was at.
    goal_x: Option<Pixels>,
    selecting: bool,
    scroll: Point<Pixels>,
    /// The selection, text length and size the scroll last followed the caret for: it follows
    /// again when one changes, and otherwise stays where the wheel put it.
    followed: Option<(Range<usize>, usize, gpui::Size<Pixels>)>,
    layout: Layout,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<InputEvent> for InputState {}

impl Focusable for InputState {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl InputState {
    /// A one-line field.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::init(cx);
        let focus = cx.focus_handle().tab_stop(true);
        let subscriptions = vec![
            cx.on_focus(&focus, window, |_, _, cx| cx.emit(InputEvent::Focus)),
            cx.on_blur(&focus, window, |this, _, cx| {
                this.selecting = false;
                cx.emit(InputEvent::Blur)
            }),
        ];
        Self {
            focus,
            text: String::new(),
            selected: 0..0,
            reversed: false,
            marked: None,
            placeholder: SharedString::default(),
            masked: false,
            multiline: false,
            code: false,
            version: 0,
            read_only: false,
            soft_wrap: false,
            line_comment: None,
            indent: SharedString::new_static(INDENT),
            error: None,
            highlighter: None,
            highlights: None,
            highlighted: None,
            highlighting: None,
            pending_edits: Vec::new(),
            find: None,
            goto: None,
            center: false,
            code_layout: code::CodeLayout::default(),
            rows: (1, 1),
            submit_on_enter: false,
            keyboard: None,
            max_chars: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
            goal_x: None,
            selecting: false,
            scroll: Point::default(),
            followed: None,
            layout: Layout::default(),
            _subscriptions: subscriptions,
        }
    }

    /// A field of many lines that wraps its text, two rows tall to begin with and as tall as
    /// its text up to ten (see [`auto_grow`](Self::auto_grow)).
    pub fn textarea(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            multiline: true,
            rows: (2, 10),
            ..Self::new(window, cx)
        }
    }

    /// A code editor: lines that don't wrap (it scrolls sideways to the caret), in the theme's
    /// monospace font, with line numbers beside them ([`Input::line_numbers`]). It fills the
    /// height its host gives it, and draws only the rows in view, so a long file costs what
    /// shows. Tab puts in two spaces (or moves every selected line in), Shift-Tab moves the line
    /// out, Enter keeps the line's indent, and Ctrl-Tab and Ctrl-Shift-Tab move the keyboard on.
    pub fn code(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            multiline: true,
            code: true,
            rows: (1, usize::MAX),
            ..Self::new(window, cx)
        }
    }

    /// Colours the text as code in `language` with `highlight`: gpui-core's `highlight`
    /// feature makes one (`Highlighter::new().into_fn(SyntaxTheme::from_theme(theme))`, which
    /// knows YAML among others), or a host brings its own. It's worked out again only when the
    /// text changes, away from the window's thread, so a long file's typing never waits for it;
    /// meanwhile the colours there move with the text. Ranges out of order, overlapping or off a
    /// character's edge are passed over.
    pub fn highlight(
        mut self,
        highlight: crate::text::HighlightFn,
        language: impl Into<SharedString>,
    ) -> Self {
        self.highlighter = Some((highlight, language.into()));
        self
    }

    /// Changes the colouring, or takes it away with `None`.
    pub fn set_highlight(
        &mut self,
        highlight: Option<(crate::text::HighlightFn, SharedString)>,
        cx: &mut Context<Self>,
    ) {
        self.highlighter = highlight;
        self.highlights = None;
        self.highlighted = None;
        self.highlighting = None;
        self.pending_edits.clear();
        self.code_layout.forget_shaped();
        cx.notify();
    }

    /// Marks line `line` (counted from 0) as wrong, with `message` drawn after its text and its
    /// number in the error colour: the server's complaint about the text as it is (a policy that
    /// didn't parse). It goes by itself when the text changes, or with `None`. Assistive tech
    /// reads it as the field's description.
    pub fn set_error_line(&mut self, error: Option<(usize, SharedString)>, cx: &mut Context<Self>) {
        self.error = error.map(|(line, message)| (line, message, self.version));
        cx.notify();
    }

    /// The line marked wrong and its message, while the text is still what it was marked for.
    pub fn error_line(&self) -> Option<(usize, SharedString)> {
        self.error
            .as_ref()
            .filter(|(_, _, version)| *version == self.version)
            .map(|(line, message, _)| (*line, message.clone()))
    }

    /// Whether nothing typed, pasted, cut or undone can change the text (see
    /// [`set_read_only`](Self::set_read_only)).
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    /// Makes the text read-only, or editable again: read-only, it can still be selected,
    /// copied, searched and gone through (a file that can't be saved). The host's own
    /// [`set_value`](Self::set_value) still changes it.
    pub fn set_read_only(&mut self, read_only: bool, cx: &mut Context<Self>) {
        if self.read_only != read_only {
            self.read_only = read_only;
            cx.notify();
        }
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// What starts a line comment in a code editor's language (`//`, `#`, `--`): ⌘/ comments
    /// the selected lines with it, or takes it off. Without one, ⌘/ goes on to the host.
    pub fn line_comment(mut self, token: impl Into<SharedString>) -> Self {
        self.line_comment = Some(token.into());
        self
    }

    /// Changes what starts a line comment (see [`line_comment`](Self::line_comment)).
    pub fn set_line_comment(&mut self, token: Option<SharedString>, cx: &mut Context<Self>) {
        self.line_comment = token.filter(|t| !t.is_empty());
        cx.notify();
    }

    /// What Tab puts in a code editor and Shift-Tab takes out: two spaces unless told
    /// otherwise; a host that reads a file indented with tabs, or four spaces, says so.
    pub fn set_indent(&mut self, unit: SharedString) {
        if !unit.is_empty() {
            self.indent = unit;
        }
    }

    /// Whether a code editor's long lines wrap at its width (⌥Z), rather than scrolling
    /// sideways.
    pub fn soft_wrap(&self) -> bool {
        self.soft_wrap
    }

    /// Wraps a code editor's long lines at its width, or lets them run on.
    pub fn set_soft_wrap(&mut self, wrap: bool, cx: &mut Context<Self>) {
        if self.soft_wrap != wrap {
            self.soft_wrap = wrap;
            self.scroll.x = px(0.);
            self.followed = None;
            self.code_layout.forget_shaped();
            cx.notify();
        }
    }

    /// The caret's line and column, both from 0 (the column in characters, a tab as one): a
    /// status bar's "Ln 12, Col 5" is one more of each.
    pub fn cursor_position(&self) -> (usize, usize) {
        let c = self.cursor().min(self.text.len());
        let line = if self.code {
            self.code_layout.lines(&self.text, self.version).line_of(c)
        } else {
            self.text[..c].matches('\n').count()
        };
        let start = self.text[..c].rfind('\n').map_or(0, |i| i + 1);
        (line, self.text[start..c].chars().count())
    }

    /// Puts the caret at `line` and `column` (both from 0, the column in characters; each is
    /// kept inside the text), and scrolls there: to the middle of the view when it's out of it.
    pub fn go_to(
        &mut self,
        line: usize,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = window;
        let range = {
            let lines = self.code_layout.lines(&self.text, self.version);
            let line = line.min(lines.count().saturating_sub(1));
            lines.range(line, self.text.len())
        };
        let at = self.text[range.clone()]
            .char_indices()
            .nth(column)
            .map_or(range.end, |(i, _)| range.start + i);
        self.goal_x = None;
        self.move_to(at, cx);
        self.center = true;
    }

    /// Asks for the colours of the text as it is now, away from the window's thread, unless
    /// they're on their way or already for it. Once they come, the edits made meanwhile move
    /// them to the text as it is then, and they're asked for again if it changed.
    fn request_highlight(&mut self, cx: &mut Context<Self>) {
        let Some((f, lang)) = self.highlighter.clone() else {
            return;
        };
        if self.masked || self.highlighting.is_some() || self.highlighted == Some(self.version) {
            return;
        }
        let (text, version) = (self.text.clone(), self.version);
        self.pending_edits.clear();
        self.highlighting = Some(cx.spawn(async move |this, cx| {
            let spans = cx
                .background_spawn(async move {
                    let spans = f(&lang, &text);
                    code::sanitize_spans(spans, &text)
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.highlighting = None;
                let mut spans = spans;
                for e in std::mem::take(&mut s.pending_edits) {
                    code::shift(&mut spans, e.start, e.old, e.new);
                }
                s.highlights = Some(spans);
                s.highlighted = Some(version);
                s.code_layout.forget_shaped();
                if version != s.version {
                    s.request_highlight(cx);
                }
                cx.notify();
            });
        }));
    }

    /// After every change to the text: its version moves on, and the colours follow the edit
    /// until they're worked out again. `start`, `old` and `new` say what changed: `old` bytes
    /// at `start` are `new` bytes now.
    fn edited(&mut self, start: usize, old: usize, new: usize) {
        self.version += 1;
        if let Some(h) = self.highlights.as_mut() {
            code::shift(h, start, old, new);
        }
        if self.highlighting.is_some() {
            self.pending_edits.push(Edit { start, old, new });
        }
    }

    /// Puts `new` in place of `range` in the text, as an edit (see [`edited`](Self::edited)).
    fn splice(&mut self, range: Range<usize>, new: &str) {
        self.text.replace_range(range.clone(), new);
        self.edited(range.start, range.len(), new.len());
    }

    /// Replaces the whole text with `new`: what changed is found from its ends, so the colours
    /// keep their places outside it.
    fn replace_whole(&mut self, new: String) -> String {
        let old = std::mem::replace(&mut self.text, new);
        let (a, b) = (old.as_bytes(), self.text.as_bytes());
        let mut start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        while start > 0 && !(old.is_char_boundary(start) && self.text.is_char_boundary(start)) {
            start -= 1;
        }
        let room = a.len().min(b.len()) - start;
        let mut end = a
            .iter()
            .rev()
            .zip(b.iter().rev())
            .take(room)
            .take_while(|(x, y)| x == y)
            .count();
        while end > 0
            && !(old.is_char_boundary(a.len() - end) && self.text.is_char_boundary(b.len() - end))
        {
            end -= 1;
        }
        self.edited(start, a.len() - start - end, b.len() - start - end);
        old
    }

    /// What it shows while empty.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Shows a dot for every character (a password), and won't copy or cut.
    pub fn masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    /// Masks the text or shows it (a password's Reveal), keeping the text and the selection.
    /// Masked, it won't copy or cut, and the platform keyboard is told it's secure entry.
    pub fn set_masked(&mut self, masked: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.masked != masked {
            self.masked = masked;
            window.notify_text_input_changed(&self.focus);
            cx.notify();
        }
    }

    /// Selects all its text, as ⌘A does (the field's focus is the host's to give).
    pub fn select_all(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = 0..self.text.len();
        self.reversed = false;
        cx.notify();
    }

    /// The text it starts with, the caret at its end (a code editor's at its start, so it
    /// opens on the top of the file).
    pub fn default_value(mut self, text: impl Into<String>) -> Self {
        self.text = sanitize(text.into(), self.multiline);
        self.version += 1;
        self.highlights = None;
        let at = if self.code { 0 } else { self.text.len() };
        self.selected = at..at;
        self
    }

    /// A textarea's height: as tall as its text, from `min` rows to `max` (then it scrolls).
    pub fn auto_grow(mut self, min: usize, max: usize) -> Self {
        let min = min.max(1);
        self.rows = (min, max.max(min));
        self
    }

    /// What the on-screen keyboard offers (autocorrect, capitals, suggestions, its return
    /// key), instead of what the field works out: a sentence-case keyboard with suggestions for
    /// text, none of that for a masked field; Enter on a textarea's return key, Send if it
    /// submits on Enter, Done on one line.
    pub fn keyboard(mut self, keyboard: TextInputConfiguration) -> Self {
        self.keyboard = Some(keyboard);
        self
    }

    /// Whether Enter in a textarea is [`InputEvent::PressEnter`] (Shift-Enter makes a new line).
    pub fn submit_on_enter(mut self, submit: bool) -> Self {
        self.submit_on_enter = submit;
        self
    }

    /// The most characters (Unicode scalar values) typing, pasting and the input method can
    /// make it, as the web's `maxlength`: past it, typing does nothing and a paste is cut to
    /// fit, at a whole character as the eye sees it. While the input method is still composing,
    /// its text isn't counted until it's committed. The host's own `set_value` isn't cut.
    pub fn max_chars(mut self, max: usize) -> Self {
        self.max_chars = Some(max);
        self
    }

    /// Changes the limit, or removes it with `None`. Text already longer stays.
    pub fn set_max_chars(&mut self, max: Option<usize>) {
        self.max_chars = max;
    }

    /// Its text.
    pub fn value(&self) -> SharedString {
        SharedString::from(self.text.clone())
    }

    /// Replaces its text and puts the caret at the end. This isn't an edit: it's not undone, and
    /// it isn't announced as [`InputEvent::Change`].
    pub fn set_value(
        &mut self,
        text: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = sanitize(text.into(), self.multiline);
        if text != self.text {
            self.replace_whole(text);
        }
        let end = self.text.len();
        self.selected = end..end;
        self.marked = None;
        self.undo.clear();
        self.redo.clear();
        self.last_edit = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    /// Changes what it shows while empty.
    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.placeholder = placeholder.into();
        cx.notify();
    }

    /// Gives it the focus.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }

    /// Gives it the focus and asks for the on-screen keyboard, as a press on it does: for a
    /// press of the host's own that stands for one on the field (an addon beside it, a cover
    /// over it). It asks even when the field already has the focus, as a keyboard swiped away
    /// comes back only when asked for.
    pub fn focus_with_keyboard(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
        request_keyboard(window);
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    /// The selection, as byte offsets into [`value`](Self::value).
    pub fn selection(&self) -> Range<usize> {
        self.selected.clone()
    }

    /// Selects `range` (byte offsets, put on character boundaries).
    pub fn select(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        let start = self.boundary(range.start.min(self.text.len()));
        let end = self.boundary(range.end.min(self.text.len()));
        self.selected = start.min(end)..start.max(end);
        self.reversed = end < start;
        cx.notify();
    }

    fn boundary(&self, mut i: usize) -> usize {
        while i > 0 && !self.text.is_char_boundary(i) {
            i -= 1;
        }
        i
    }

    // ---- The caret and the selection.

    fn cursor(&self) -> usize {
        if self.reversed {
            self.selected.start
        } else {
            self.selected.end
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected = offset..offset;
        self.reversed = false;
        self.last_edit = None;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.reversed {
            self.selected.start = offset;
        } else {
            self.selected.end = offset;
        }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        self.last_edit = None;
        cx.notify();
    }

    fn previous_grapheme(&self, offset: usize) -> usize {
        self.text[..offset]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next_grapheme(&self, offset: usize) -> usize {
        self.text[offset..]
            .grapheme_indices(true)
            .nth(1)
            .map_or(self.text.len(), |(i, _)| offset + i)
    }

    /// The start of the word before `offset` (skipping spaces and punctuation first), as macOS.
    fn previous_word(&self, offset: usize) -> usize {
        let mut at = offset;
        let mut seen_word = false;
        for (i, w) in self.text[..offset].split_word_bound_indices().rev() {
            let is_word = w.chars().any(char::is_alphanumeric);
            if is_word {
                seen_word = true;
                at = i;
            } else if seen_word {
                break;
            } else {
                at = i;
            }
        }
        at
    }

    /// The end of the word after `offset` (skipping spaces and punctuation first), as macOS.
    fn next_word(&self, offset: usize) -> usize {
        let mut at = offset;
        for (i, w) in self.text[offset..].split_word_bound_indices() {
            at = offset + i + w.len();
            if w.chars().any(char::is_alphanumeric) {
                break;
            }
        }
        at
    }

    fn word_at(&self, offset: usize) -> Range<usize> {
        for (i, w) in self.text.split_word_bound_indices() {
            if offset >= i && offset < i + w.len() {
                return i..i + w.len();
            }
        }
        self.text.len()..self.text.len()
    }

    fn line_start(&self, offset: usize) -> usize {
        if !self.multiline {
            return 0;
        }
        // The start of the row the caret is on, wrapped or not.
        if let Some(p) = self.position_for(offset)
            && let Some(i) = self.index_for(point(px(-1e6), p.y))
        {
            return i;
        }
        self.text[..offset].rfind('\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self, offset: usize) -> usize {
        if !self.multiline {
            return self.text.len();
        }
        // A wrapped row ends before its trailing space, on the next row's start.
        if let Some(p) = self.position_for(offset)
            && let Some(i) = self.index_for(point(px(1e6), p.y))
        {
            return i;
        }
        self.text[offset..]
            .find('\n')
            .map_or(self.text.len(), |i| offset + i)
    }

    /// The caret one row up (-1) or down (+1), keeping to the column it came from.
    fn vertical(&mut self, dir: f32) -> Option<usize> {
        let at = self.position_for(self.cursor())?;
        let x = *self.goal_x.get_or_insert(at.x);
        let y = at.y + self.layout.line_height * (0.5 + dir);
        if y < px(0.) {
            return Some(0);
        }
        let total = self.content_height();
        if y >= total {
            return Some(self.text.len());
        }
        self.index_for(point(x, y))
    }

    // ---- Text, shown and stored.

    /// The shown text: a dot for each character when masked.
    fn shown(&self) -> String {
        if self.masked {
            "•".repeat(self.text.chars().count())
        } else {
            self.text.clone()
        }
    }

    /// An offset in the text to one in the shown text.
    fn to_shown(&self, offset: usize) -> usize {
        if self.masked {
            self.text[..offset].chars().count() * '•'.len_utf8()
        } else {
            offset
        }
    }

    fn text_offset(&self, offset: usize) -> usize {
        if self.masked {
            let n = offset / '•'.len_utf8();
            self.text
                .char_indices()
                .nth(n)
                .map_or(self.text.len(), |(i, _)| i)
        } else {
            offset.min(self.text.len())
        }
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8 = 0;
        let mut utf16 = 0;
        for ch in self.text.chars() {
            if utf16 >= offset {
                break;
            }
            utf16 += ch.len_utf16();
            utf8 += ch.len_utf8();
        }
        utf8
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        self.text[..offset].chars().map(char::len_utf16).sum()
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(r.start)..self.offset_to_utf16(r.end)
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(r.start)..self.offset_from_utf16(r.end)
    }

    // ---- Editing.

    fn checkpoint(&mut self, kind: EditKind) {
        if kind == EditKind::Typing && self.last_edit == Some(EditKind::Typing) {
            return;
        }
        self.undo.push(Snapshot {
            text: self.text.clone(),
            selected: self.selected.clone(),
        });
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.last_edit = Some(kind);
    }

    /// Puts `new` in place of `range` and the caret after it.
    fn replace(
        &mut self,
        range: Range<usize>,
        new: &str,
        kind: EditKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let mut new = sanitize(new.to_string(), self.multiline);
        if let Some(max) = self.max_chars {
            let kept = self.text.chars().count() - self.text[range.clone()].chars().count();
            new = fit(&new, max.saturating_sub(kept));
        }
        if range.is_empty() && new.is_empty() {
            return;
        }
        let kind = if new.contains(' ') || new.contains('\n') {
            EditKind::Other
        } else {
            kind
        };
        self.checkpoint(kind);
        self.splice(range.clone(), &new);
        let end = range.start + new.len();
        self.selected = end..end;
        self.reversed = false;
        self.marked = None;
        self.goal_x = None;
        if kind == EditKind::Other {
            self.last_edit = None;
        }
        window.notify_text_input_changed(&self.focus);
        cx.emit(InputEvent::Change);
        cx.notify();
    }

    fn delete_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            let c = self.cursor();
            let range = c.min(offset)..c.max(offset);
            self.replace(range, "", EditKind::Other, window, cx);
        } else {
            self.replace(self.selected.clone(), "", EditKind::Other, window, cx);
        }
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.previous_grapheme(self.cursor());
        self.delete_to(to, window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.next_grapheme(self.cursor());
        self.delete_to(to, window, cx);
    }

    fn delete_word_left(
        &mut self,
        _: &DeleteWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let to = if self.masked {
            0
        } else {
            self.previous_word(self.cursor())
        };
        self.delete_to(to, window, cx);
    }

    fn delete_word_right(
        &mut self,
        _: &DeleteWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let to = if self.masked {
            self.text.len()
        } else {
            self.next_word(self.cursor())
        };
        self.delete_to(to, window, cx);
    }

    fn delete_to_line_start(
        &mut self,
        _: &DeleteToLineStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let to = self.line_start(self.cursor());
        self.delete_to(to, window, cx);
    }

    fn delete_to_line_end(
        &mut self,
        _: &DeleteToLineEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let c = self.cursor();
        let end = self.line_end(c);
        // At the end of a line, ⌃K takes the line break, as Cocoa's does.
        let to = if end == c { self.next_grapheme(c) } else { end };
        self.delete_to(to, window, cx);
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        if self.selected.is_empty() {
            self.move_to(self.previous_grapheme(self.cursor()), cx);
        } else {
            self.move_to(self.selected.start, cx);
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        if self.selected.is_empty() {
            self.move_to(self.next_grapheme(self.cursor()), cx);
        } else {
            self.move_to(self.selected.end, cx);
        }
    }

    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        if !self.multiline {
            return self.move_to(0, cx);
        }
        let to = self.vertical(-1.).unwrap_or(0);
        let goal = self.goal_x;
        self.move_to(to, cx);
        self.goal_x = goal;
    }

    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        if !self.multiline {
            return self.move_to(self.text.len(), cx);
        }
        let to = self.vertical(1.).unwrap_or(self.text.len());
        let goal = self.goal_x;
        self.move_to(to, cx);
        self.goal_x = goal;
    }

    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        let to = if self.masked {
            0
        } else {
            self.previous_word(self.cursor())
        };
        self.move_to(to, cx);
    }

    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        let to = if self.masked {
            self.text.len()
        } else {
            self.next_word(self.cursor())
        };
        self.move_to(to, cx);
    }

    fn line_start_action(&mut self, _: &LineStart, _: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        self.move_to(self.line_start(self.cursor()), cx);
    }

    fn line_end_action(&mut self, _: &LineEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        self.move_to(self.line_end(self.cursor()), cx);
    }

    fn doc_start(&mut self, _: &DocStart, _: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        self.move_to(0, cx);
    }

    fn doc_end(&mut self, _: &DocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        self.move_to(self.text.len(), cx);
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        self.select_to(self.previous_grapheme(self.cursor()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        self.select_to(self.next_grapheme(self.cursor()), cx);
    }

    fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.multiline {
            self.vertical(-1.).unwrap_or(0)
        } else {
            0
        };
        let goal = self.goal_x;
        self.select_to(to, cx);
        self.goal_x = goal;
    }

    fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        let end = self.text.len();
        let to = if self.multiline {
            self.vertical(1.).unwrap_or(end)
        } else {
            end
        };
        let goal = self.goal_x;
        self.select_to(to, cx);
        self.goal_x = goal;
    }

    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.masked {
            0
        } else {
            self.previous_word(self.cursor())
        };
        self.select_to(to, cx);
    }

    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.masked {
            self.text.len()
        } else {
            self.next_word(self.cursor())
        };
        self.select_to(to, cx);
    }

    fn select_line_start(&mut self, _: &SelectLineStart, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.line_start(self.cursor()), cx);
    }

    fn select_line_end(&mut self, _: &SelectLineEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.line_end(self.cursor()), cx);
    }

    fn select_doc_start(&mut self, _: &SelectDocStart, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, cx);
    }

    fn select_doc_end(&mut self, _: &SelectDocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.text.len(), cx);
    }

    fn on_select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.select_all(window, cx);
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.masked && !self.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.text[self.selected.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.masked && !self.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.text[self.selected.clone()].to_string(),
            ));
            self.replace(self.selected.clone(), "", EditKind::Other, window, cx);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace(self.selected.clone(), &text, EditKind::Other, window, cx);
        }
    }

    fn undo_action(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if let Some(s) = self.undo.pop() {
            let selected = self.selected.clone();
            let old = self.replace_whole(s.text);
            self.redo.push(Snapshot {
                text: old,
                selected,
            });
            self.selected = s.selected;
            self.reversed = false;
            self.marked = None;
            self.last_edit = None;
            window.notify_text_input_changed(&self.focus);
            cx.emit(InputEvent::Change);
            cx.notify();
        }
    }

    fn redo_action(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if let Some(s) = self.redo.pop() {
            let selected = self.selected.clone();
            let old = self.replace_whole(s.text);
            self.undo.push(Snapshot {
                text: old,
                selected,
            });
            self.selected = s.selected;
            self.reversed = false;
            self.marked = None;
            self.last_edit = None;
            window.notify_text_input_changed(&self.focus);
            cx.emit(InputEvent::Change);
            cx.notify();
        }
    }

    /// A new line, keeping a code editor's indent: one more after a line that opens a block
    /// (ending in `{`, `[`, `(` or `:`), and between a pair of brackets the closing one on a
    /// line of its own after the caret's.
    fn break_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut text = String::from("\n");
        let mut after = None;
        if self.code {
            let at = self.selected.start;
            let start = self.text[..at].rfind('\n').map_or(0, |i| i + 1);
            let indent: String = self.text[start..at]
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            text.push_str(&indent);
            let before = self.text[start..at].trim_end();
            // A colon opens a block only in Python: in YAML it ends a key, often a list's.
            let python = self
                .highlighter
                .as_ref()
                .is_some_and(|(_, l)| l == "python");
            let opens = before.ends_with(['{', '[', '('])
                || (python && before.ends_with(':') && !before.ends_with("::"));
            if opens {
                text.push_str(&self.indent);
                let next = self.text[self.selected.end..].chars().next();
                let pair = matches!(
                    (before.chars().last(), next),
                    (Some('{'), Some('}')) | (Some('['), Some(']')) | (Some('('), Some(')'))
                );
                if pair {
                    after = Some(format!("\n{indent}"));
                }
            }
        }
        let range = self.selected.clone();
        match after {
            // The closing bracket's line after the caret's, the caret staying on its own.
            Some(rest) if !self.read_only => {
                let caret = range.start + text.len();
                text.push_str(&rest);
                self.replace(range, &text, EditKind::Other, window, cx);
                self.selected = caret..caret;
            }
            _ => self.replace(range, &text, EditKind::Other, window, cx),
        }
    }

    fn indent(&mut self, _: &Indent, window: &mut Window, cx: &mut Context<Self>) {
        // Not while the find bar has the keyboard.
        if !self.code || !self.focus.is_focused(window) {
            cx.propagate();
        } else if self.selected.is_empty() {
            let unit = self.indent.clone();
            self.replace(self.selected.clone(), &unit, EditKind::Other, window, cx);
        } else {
            self.reindent(true, window, cx);
        }
    }

    fn outdent(&mut self, _: &Outdent, window: &mut Window, cx: &mut Context<Self>) {
        if self.code && self.focus.is_focused(window) {
            self.reindent(false, window, cx);
        } else {
            cx.propagate();
        }
    }

    /// Moves every line the selection touches in (`more`) or out by one indent. A selection
    /// stays on the lines; a caret stays where it was in its line.
    fn reindent(&mut self, more: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let unit = self.indent.clone();
        let unit = unit.as_ref();
        let (a, b) = (self.selected.start, self.selected.end);
        let first = self.text[..a].rfind('\n').map_or(0, |i| i + 1);
        // A selection ending at a line's start doesn't take that line.
        let b = if b > a && self.text[..b].ends_with('\n') {
            b - 1
        } else {
            b
        };
        let end = self.text[b..].find('\n').map_or(self.text.len(), |i| b + i);
        let block = &self.text[first..end];
        let mut moved = 0isize;
        let new = block
            .split('\n')
            .enumerate()
            .map(|(i, line)| {
                let out = if more {
                    format!("{unit}{line}")
                } else {
                    line.strip_prefix(unit)
                        .or_else(|| line.strip_prefix([' ', '\t']))
                        .unwrap_or(line)
                        .to_string()
                };
                if i == 0 {
                    moved = out.len() as isize - line.len() as isize;
                }
                out
            })
            .collect::<Vec<_>>()
            .join("\n");
        if new == block {
            return;
        }
        if let Some(max) = self.max_chars
            && self.text.chars().count() - block.chars().count() + new.chars().count() > max
        {
            return;
        }
        let caret = self.selected.is_empty();
        self.checkpoint(EditKind::Other);
        self.splice(first..end, &new);
        self.selected = if caret {
            let at = (a as isize + moved).max(first as isize) as usize;
            at..at
        } else {
            first..first + new.len()
        };
        self.reversed = false;
        self.marked = None;
        self.goal_x = None;
        self.last_edit = None;
        window.notify_text_input_changed(&self.focus);
        cx.emit(InputEvent::Change);
        cx.notify();
    }

    // ---- Find.

    fn find_open(&mut self, _: &FindOpen, window: &mut Window, cx: &mut Context<Self>) {
        if !self.code {
            cx.propagate();
            return;
        }
        self.open_find(false, window, cx);
    }

    fn find_replace(&mut self, _: &FindReplace, window: &mut Window, cx: &mut Context<Self>) {
        if !self.code {
            cx.propagate();
            return;
        }
        self.open_find(!self.read_only, window, cx);
    }

    /// Opens the find bar (and its replace row with `replacing`), what's selected on one line
    /// as its query, the keyboard in the query.
    fn open_find(&mut self, replacing: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.goto = None;
        if self.find.is_none() {
            let query = cx.new(|cx| InputState::new(window, cx).placeholder("Find"));
            let replace = cx.new(|cx| InputState::new(window, cx).placeholder("Replace"));
            let events = cx.subscribe_in(
                &query,
                window,
                |this: &mut Self, _, e: &InputEvent, _, cx| match e {
                    InputEvent::Change => {
                        // From where the selection starts: what's typed is found as it grows.
                        let from = this.selected.start;
                        this.refind(cx);
                        this.go_to_match(from, 1, cx);
                    }
                    InputEvent::PressEnter { secondary } => {
                        let from = if *secondary {
                            this.selected.start
                        } else {
                            this.selected.end
                        };
                        this.go_to_match(from, if *secondary { -1 } else { 1 }, cx);
                    }
                    _ => {}
                },
            );
            let replace_events = cx.subscribe_in(
                &replace,
                window,
                |this: &mut Self, _, e: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = e {
                        this.replace_one(window, cx);
                    }
                },
            );
            self.find = Some(Find {
                query,
                replace,
                open: false,
                replacing: false,
                matches: Vec::new(),
                for_version: u64::MAX,
                for_query: String::new(),
                _events: [events, replace_events],
            });
        }
        let Some(f) = self.find.as_mut() else { return };
        f.open = true;
        f.replacing = replacing;
        let query = f.query.clone();
        // A selection on one line is what's looked for.
        if !self.selected.is_empty() && !self.text[self.selected.clone()].contains('\n') {
            let text = self.text[self.selected.clone()].to_string();
            query.update(cx, |q, cx| q.set_value(text, window, cx));
        }
        query.update(cx, |q, cx| {
            q.select_all(window, cx);
            q.focus(window, cx);
        });
        self.refind(cx);
        cx.notify();
    }

    fn find_next(&mut self, _: &FindNext, _: &mut Window, cx: &mut Context<Self>) {
        if !self.code || self.find.is_none() {
            cx.propagate();
            return;
        }
        self.refind(cx);
        self.go_to_match(self.selected.end, 1, cx);
    }

    fn find_previous(&mut self, _: &FindPrevious, _: &mut Window, cx: &mut Context<Self>) {
        if !self.code || self.find.is_none() {
            cx.propagate();
            return;
        }
        self.refind(cx);
        self.go_to_match(self.selected.start, -1, cx);
    }

    fn find_close(&mut self, _: &FindClose, window: &mut Window, cx: &mut Context<Self>) {
        if self.goto.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
            return;
        }
        match self.find.as_mut() {
            Some(f) if f.open => {
                f.open = false;
                window.focus(&self.focus, cx);
                cx.notify();
            }
            _ => cx.propagate(),
        }
    }

    /// Replaces the match that's selected with the replace row's text and selects the next;
    /// with none selected, selects the next.
    fn replace_one(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        self.refind(cx);
        let Some(f) = self.find.as_ref() else { return };
        let with = f.replace.read(cx).value().to_string();
        if f.matches.contains(&self.selected) {
            let at = self.selected.start;
            self.replace(self.selected.clone(), &with, EditKind::Other, window, cx);
            self.refind(cx);
            self.go_to_match(at + with.len(), 1, cx);
        } else {
            self.go_to_match(self.selected.end, 1, cx);
        }
    }

    fn replace_all_action(&mut self, _: &ReplaceAll, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_all(window, cx);
    }

    /// Replaces every match with the replace row's text, as one step to undo.
    fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        self.refind(cx);
        let Some(f) = self.find.as_ref() else { return };
        if f.matches.is_empty() {
            return;
        }
        let with = f.replace.read(cx).value().to_string();
        let matches = f.matches.clone();
        self.checkpoint(EditKind::Other);
        let mut out = String::with_capacity(self.text.len());
        let mut at = 0;
        for r in &matches {
            out.push_str(&self.text[at..r.start]);
            out.push_str(&with);
            at = r.end;
        }
        out.push_str(&self.text[at..]);
        let first = matches[0].start;
        self.replace_whole(out);
        let end = first + with.len();
        self.selected = end..end;
        self.reversed = false;
        self.marked = None;
        self.goal_x = None;
        self.last_edit = None;
        self.refind(cx);
        window.notify_text_input_changed(&self.focus);
        cx.emit(InputEvent::Change);
        cx.notify();
    }

    fn go_to_line(&mut self, _: &GoToLine, window: &mut Window, cx: &mut Context<Self>) {
        if !self.code {
            cx.propagate();
            return;
        }
        if let Some(f) = self.find.as_mut() {
            f.open = false;
        }
        let (line, _) = self.cursor_position();
        let field = cx.new(|cx| {
            InputState::new(window, cx).placeholder(format!("Line {}, or line:column", line + 1))
        });
        let events = cx.subscribe_in(
            &field,
            window,
            |this: &mut Self, field, e: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = e {
                    let typed = field.read(cx).value().to_string();
                    if let Some((line, column)) = parse_line_column(&typed) {
                        this.goto = None;
                        this.go_to(line, column, window, cx);
                        window.focus(&this.focus, cx);
                        cx.notify();
                    }
                }
            },
        );
        field.update(cx, |f, cx| f.focus(window, cx));
        self.goto = Some(GoTo {
            field,
            _events: events,
        });
        cx.notify();
    }

    /// ⌘/: comments every line the selection touches with the language's line comment, or
    /// takes it off when every one of them (blank ones aside) has it, as VS Code does: put at
    /// the lines' least indent, with a space after it; taken off with the space after it.
    fn toggle_comment(&mut self, _: &ToggleComment, window: &mut Window, cx: &mut Context<Self>) {
        let Some(token) = self.line_comment.clone().filter(|_| self.code) else {
            cx.propagate();
            return;
        };
        if self.read_only {
            return;
        }
        let (a, b) = (self.selected.start, self.selected.end);
        let first = self.text[..a].rfind('\n').map_or(0, |i| i + 1);
        let b = if b > a && self.text[..b].ends_with('\n') {
            b - 1
        } else {
            b
        };
        let end = self.text[b..].find('\n').map_or(self.text.len(), |i| b + i);
        let block = self.text[first..end].to_string();
        let lines: Vec<&str> = block.split('\n').collect();
        let blank = |l: &str| l.trim().is_empty();
        let indent_of = |l: &str| l.len() - l.trim_start_matches([' ', '\t']).len();
        let all = lines.iter().any(|l| !blank(l))
            && lines.iter().filter(|l| !blank(l)).all(|l| {
                l.trim_start_matches([' ', '\t'])
                    .starts_with(token.as_ref())
            });
        let least = lines
            .iter()
            .filter(|l| !blank(l))
            .map(|l| indent_of(l))
            .min()
            .unwrap_or(0);
        // Each line's change: where in the block, how much went, and what came.
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        let mut at = first;
        for l in &lines {
            if !blank(l) || lines.len() == 1 {
                if all {
                    let i = indent_of(l);
                    if l[i..].starts_with(token.as_ref()) {
                        let mut n = token.len();
                        if l[i + n..].starts_with(' ') {
                            n += 1;
                        }
                        edits.push((at + i, n, String::new()));
                    }
                } else {
                    let i = least.min(l.len());
                    edits.push((at + i, 0, format!("{token} ")));
                }
            }
            at += l.len() + 1;
        }
        if edits.is_empty() {
            return;
        }
        let map = |o: usize| -> usize {
            let mut moved = o as isize;
            for (p, gone, came) in &edits {
                if o >= p + gone {
                    moved += came.len() as isize - *gone as isize;
                } else if o > *p {
                    moved -= (o - p) as isize;
                }
            }
            moved.max(0) as usize
        };
        let (sa, sb) = (map(self.selected.start), map(self.selected.end));
        let caret = self.selected.is_empty();
        self.checkpoint(EditKind::Other);
        for (p, gone, came) in edits.iter().rev() {
            self.splice(*p..p + gone, came);
        }
        self.selected = if caret { sa..sa } else { sa..sb };
        self.marked = None;
        self.goal_x = None;
        self.last_edit = None;
        window.notify_text_input_changed(&self.focus);
        cx.emit(InputEvent::Change);
        cx.notify();
    }

    fn toggle_soft_wrap(&mut self, _: &ToggleSoftWrap, _: &mut Window, cx: &mut Context<Self>) {
        if !self.code {
            cx.propagate();
            return;
        }
        let wrap = !self.soft_wrap;
        self.set_soft_wrap(wrap, cx);
    }

    /// Finds the query in the text again if either changed: case aside where that keeps every
    /// character's place, as written otherwise.
    fn refind(&mut self, cx: &App) {
        let Some(f) = self.find.as_mut() else { return };
        let query = f.query.read(cx).value().to_string();
        if f.for_version == self.version && f.for_query == query {
            return;
        }
        f.matches.clear();
        if !query.is_empty() {
            let (hay, needle) = (self.text.to_lowercase(), query.to_lowercase());
            let folded = hay.len() == self.text.len() && needle.len() == query.len();
            let found: Vec<usize> = if folded {
                hay.match_indices(&needle).map(|(i, _)| i).collect()
            } else {
                self.text.match_indices(&query).map(|(i, _)| i).collect()
            };
            f.matches = found
                .into_iter()
                .map(|i| i..i + query.len())
                .filter(|r| {
                    self.text.is_char_boundary(r.start) && self.text.is_char_boundary(r.end)
                })
                .take(MAX_MATCHES)
                .collect();
        }
        f.for_version = self.version;
        f.for_query = query;
    }

    /// Selects the first match at or after `from` (`dir` 1), or the last before it (-1),
    /// round the ends.
    fn go_to_match(&mut self, from: usize, dir: isize, cx: &mut Context<Self>) {
        let Some(f) = self.find.as_ref() else { return };
        let m = &f.matches;
        let pick = if dir > 0 {
            m.iter().find(|r| r.start >= from).or(m.first())
        } else {
            m.iter()
                .rev()
                .find(|r| r.end <= from && r.start < from)
                .or(m.last())
        };
        if let Some(r) = pick.cloned() {
            self.selected = r;
            self.reversed = false;
            self.goal_x = None;
            cx.notify();
        }
    }

    /// The find bar, while it's open: its field, the current match's place and how many, and
    /// its replace row's field while that shows.
    fn find_bar(&self) -> Option<FindBar> {
        let f = self.find.as_ref().filter(|f| f.open)?;
        let at = f.matches.iter().position(|r| *r == self.selected);
        let replace = (f.replacing && !self.read_only).then(|| f.replace.clone());
        Some((f.query.clone(), at, f.matches.len(), replace))
    }

    fn enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        if self.multiline && !self.submit_on_enter {
            self.break_line(window, cx);
        } else {
            cx.emit(InputEvent::PressEnter { secondary: false });
        }
    }

    fn new_line(&mut self, _: &NewLine, window: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            self.break_line(window, cx);
        } else {
            cx.emit(InputEvent::PressEnter { secondary: true });
        }
    }

    fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.show_character_palette();
    }

    // ---- The pointer.

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_with_keyboard(window, cx);
        let Some(at) = self.index_for_screen(e.position) else {
            return;
        };
        self.goal_x = None;
        match e.click_count {
            2 => {
                let w = if self.masked {
                    0..self.text.len()
                } else {
                    self.word_at(at)
                };
                self.selected = w;
                self.reversed = false;
            }
            n if n >= 3 => {
                let start = self.text[..at].rfind('\n').map_or(0, |i| i + 1);
                let end = self.text[at..]
                    .find('\n')
                    .map_or(self.text.len(), |i| at + i);
                self.selected = start..end;
                self.reversed = false;
            }
            _ if e.modifiers.shift => self.select_to(at, cx),
            _ => self.move_to(at, cx),
        }
        self.selecting = true;
        cx.notify();
    }

    fn mouse_drag(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if self.selecting
            && let Some(at) = self.index_for_screen(position)
        {
            self.select_to(at, cx);
        }
    }

    fn scroll_wheel(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        // One way at a time, as a browser's text area: a swipe down over a code editor
        // doesn't slide it sideways, and what it can't take goes on to the page.
        let delta = crate::base::scroll_delta(e, self.layout.line_height, cx);
        let visible = self.layout.bounds.size.height;
        let max = (self.content_height() - visible).max(px(0.));
        let mut moved = false;
        if self.multiline && max > px(0.) {
            let y = (self.scroll.y - delta.y).clamp(px(0.), max);
            moved |= y != self.scroll.y;
            self.scroll.y = y;
        }
        // A code editor's lines don't wrap: it scrolls sideways too.
        let max_x = (self.content_width() + CARET_ROOM - self.layout.bounds.size.width).max(px(0.));
        if self.code && max_x > px(0.) {
            let x = (self.scroll.x - delta.x).clamp(px(0.), max_x);
            moved |= x != self.scroll.x;
            self.scroll.x = x;
        }
        if moved {
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// Keeps a scroll the wheel left inside the text, after the text got shorter.
    fn keep_scroll_inside(&mut self) {
        let b = self.layout.bounds.size;
        let max_y = (self.content_height() - b.height).max(px(0.));
        self.scroll.y = self.scroll.y.clamp(px(0.), max_y);
        let max_x = if self.code {
            (self.content_width() + CARET_ROOM - b.width).max(px(0.))
        } else {
            px(0.)
        };
        self.scroll.x = self.scroll.x.clamp(px(0.), max_x);
    }

    /// The widest line's width.
    fn content_width(&self) -> Pixels {
        if self.code_laid() {
            return self.code_layout.width();
        }
        self.layout
            .lines
            .iter()
            .map(|(_, l)| l.width())
            .fold(px(0.), Pixels::max)
    }

    // ---- The layout of the last draw.

    fn content_height(&self) -> Pixels {
        let lh = self.layout.line_height;
        if self.code_laid() {
            let n = self.code_layout.lines(&self.text, self.version).count();
            return (lh * self.code_layout.total_rows(n) as f32).max(lh);
        }
        self.layout
            .lines
            .iter()
            .map(|(_, l)| l.size(lh).height)
            .sum::<Pixels>()
            .max(lh)
    }

    /// Where `offset` is, from the text's top left (before scrolling).
    fn position_for(&self, offset: usize) -> Option<Point<Pixels>> {
        if self.code_laid() {
            return self.code_position_for(offset);
        }
        let shown = self.to_shown(offset);
        let lh = self.layout.line_height;
        let mut y = px(0.);
        for (i, (start, line)) in self.layout.lines.iter().enumerate() {
            let end = start + line.len();
            let last = i + 1 == self.layout.lines.len();
            if shown <= end || last {
                let local = shown.saturating_sub(*start).min(line.len());
                let p = line.position_for_index(local, lh)?;
                return Some(point(p.x + self.layout.dx, y + p.y));
            }
            y += line.size(lh).height;
        }
        Some(point(px(0.), px(0.)))
    }

    /// The offset nearest `p`, from the text's top left (before scrolling).
    fn index_for(&self, p: Point<Pixels>) -> Option<usize> {
        if self.code_laid() {
            return self.code_index_for(p);
        }
        let lh = self.layout.line_height;
        let mut y = px(0.);
        let n = self.layout.lines.len();
        for (i, (start, line)) in self.layout.lines.iter().enumerate() {
            let h = line.size(lh).height;
            if p.y < y + h || i + 1 == n {
                let x = (p.x - self.layout.dx).max(px(0.));
                let local = point(x, (p.y - y).clamp(px(0.), h - px(0.01)));
                let at = match line.closest_index_for_position(local, lh) {
                    Ok(i) | Err(i) => i,
                };
                return Some(self.text_offset(start + at));
            }
            y += h;
        }
        Some(0)
    }

    fn index_for_screen(&self, p: Point<Pixels>) -> Option<usize> {
        let b = self.layout.bounds;
        if self.layout.lines.is_empty() && !self.code_laid() {
            return Some(0);
        }
        self.index_for(p - b.origin + self.scroll)
    }

    /// Keeps the caret in view after an edit or a move.
    fn scroll_to_cursor(&mut self) {
        let Some(c) = self.position_for(self.cursor()) else {
            return;
        };
        let b = self.layout.bounds.size;
        let lh = self.layout.line_height;
        if self.multiline {
            let center = std::mem::take(&mut self.center);
            let out = c.y < self.scroll.y || c.y + lh > self.scroll.y + b.height;
            if center && out {
                // Gone to from afar (a line number): in the middle of the view, as VS Code.
                self.scroll.y = c.y + lh / 2. - b.height / 2.;
            } else if c.y < self.scroll.y {
                self.scroll.y = c.y;
            } else if c.y + lh > self.scroll.y + b.height {
                self.scroll.y = c.y + lh - b.height;
            }
            let max = (self.content_height() - b.height).max(px(0.));
            self.scroll.y = self.scroll.y.clamp(px(0.), max);
            if self.code {
                if c.x < self.scroll.x {
                    self.scroll.x = c.x;
                } else if c.x + CARET_ROOM > self.scroll.x + b.width {
                    self.scroll.x = c.x + CARET_ROOM - b.width;
                }
                let max = (self.content_width() + CARET_ROOM - b.width).max(px(0.));
                self.scroll.x = self.scroll.x.clamp(px(0.), max);
            } else {
                self.scroll.x = px(0.);
            }
        } else {
            let caret = CARET_ROOM;
            if c.x < self.scroll.x {
                self.scroll.x = c.x;
            } else if c.x + caret > self.scroll.x + b.width {
                self.scroll.x = c.x + caret - b.width;
            }
            let width = self.layout.lines.first().map_or(px(0.), |(_, l)| l.width());
            let max = (width + caret - b.width).max(px(0.));
            self.scroll.x = self.scroll.x.clamp(px(0.), max);
            self.scroll.y = px(0.);
        }
    }
}

/// As much of `text` as fits in `room` characters, cut between graphemes.
fn fit(text: &str, room: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    for g in text.graphemes(true) {
        let n = g.chars().count();
        if used + n > room {
            break;
        }
        used += n;
        out.push_str(g);
    }
    out
}

/// One line, or many: a one-line field takes line breaks as spaces (a pasted address, say).
fn sanitize(text: String, multiline: bool) -> String {
    let text = if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text
    };
    if multiline || !text.contains('\n') {
        text
    } else {
        text.replace('\n', " ")
    }
}

impl EntityInputHandler for InputState {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range);
        actual.replace(self.range_to_utf16(&range));
        if self.masked {
            return Some("•".repeat(self.text[range].chars().count()));
        }
        Some(self.text[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected),
            reversed: self.reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = self.range_from_utf16(&range);
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.offset_to_utf16(self.text.len()))
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Committed as it is: what doesn't fit the limit is cut, as a typed commit's is.
        if let (Some(max), Some(r)) = (self.max_chars, self.marked.clone())
            && let Some(marked) = self.text.get(r.clone())
        {
            let kept = self.text.chars().count() - marked.chars().count();
            let room = max.saturating_sub(kept);
            if marked.chars().count() > room {
                let cut = fit(marked, room);
                self.splice(r.clone(), &cut);
                let end = r.start + cut.len();
                self.selected = end..end;
                self.reversed = false;
                cx.emit(InputEvent::Change);
            }
        }
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        self.replace(range, new, EditKind::Typing, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        new_selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let range = range
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        let new = sanitize(new.to_string(), self.multiline);
        self.checkpoint(EditKind::Typing);
        self.splice(range.clone(), &new);
        self.marked = (!new.is_empty()).then(|| range.start..range.start + new.len());
        let start16 = self.offset_to_utf16(range.start);
        let len16 = new.encode_utf16().count();
        self.selected = new_selected
            .map(|s| {
                self.range_from_utf16(&(start16 + s.start.min(len16)..start16 + s.end.min(len16)))
            })
            .unwrap_or_else(|| range.start + new.len()..range.start + new.len());
        self.reversed = false;
        window.notify_text_input_changed(&self.focus);
        cx.emit(InputEvent::Change);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range);
        let lh = self.layout.line_height;
        let a = self.position_for(range.start)?;
        let b = self.position_for(range.end)?;
        let origin = bounds.origin - self.scroll;
        let end = if b.y > a.y {
            point(a.x + px(1.), a.y + lh)
        } else {
            point(b.x, b.y + lh)
        };
        Some(Bounds::from_corners(origin + a, origin + end))
    }

    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let at = self.index_for_screen(p)?;
        Some(self.offset_to_utf16(at))
    }

    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
            self.replace(self.selected.clone(), &text, EditKind::Other, window, cx);
        }
    }

    /// One band per row the range covers, on screen (the platform's selection handles and its
    /// text-editing menu sit on them).
    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range);
        let lh = self.layout.line_height;
        let (Some(a), Some(b)) = (self.position_for(range.start), self.position_for(range.end))
        else {
            return Vec::new();
        };
        let origin = bounds.origin - self.scroll;
        let right = self.layout.bounds.size.width + self.scroll.x;
        let mut out = Vec::new();
        let mut row = a.y;
        while row <= b.y + px(0.5) {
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
            out.push(Bounds::from_corners(
                origin + point(x0, row),
                origin + point(x1.max(x0), row + lh),
            ));
            row += lh;
        }
        out
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        true
    }

    fn text_input_configuration(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> TextInputConfiguration {
        if let Some(k) = &self.keyboard {
            return k.clone();
        }
        let text = !self.masked;
        TextInputConfiguration {
            autocorrect: text,
            autocapitalize: if text {
                Autocapitalize::Sentences
            } else {
                Autocapitalize::None
            },
            suggestions: text,
            input_action: match (self.multiline, self.submit_on_enter) {
                (true, false) => TextInputAction::Enter,
                (true, true) => TextInputAction::Send,
                (false, _) => TextInputAction::Done,
            },
        }
    }

    /// The whole text: nothing in a field is out of the input method's reach.
    fn text_input_editable_range(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        Some(0..self.offset_to_utf16(self.text.len()))
    }
}

fn css(v: f32) -> gpui::Rems {
    rems(v / 15.)
}

/// A code editor's bar over its top right (find, go to line): a popover's look, its own key
/// context, and presses in it kept from the text under it.
fn bar(
    theme: &crate::theme::Theme,
    id: &'static str,
    context: &'static str,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .key_context(context)
        .absolute()
        .top(css(6.))
        .right(css(10.))
        .flex()
        .gap(css(6.))
        .px(css(8.))
        .py(css(4.))
        .rounded(theme.radius_md())
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .text_color(theme.popover_foreground)
        .font_family(theme.font_family.clone())
        .text_size(theme.text.sm)
        .shadow_md()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// What's typed in the go-to-line bar, `12` or `12:5` (from 1), as a line and column from 0.
fn parse_line_column(typed: &str) -> Option<(usize, usize)> {
    let mut parts = typed.trim().splitn(2, [':', ',']);
    let line: usize = parts.next()?.trim().parse().ok()?;
    let column = match parts.next() {
        Some(c) => c.trim().parse::<usize>().ok()?,
        None => 1,
    };
    Some((line.saturating_sub(1), column.saturating_sub(1)))
}

/// Draws an [`InputState`]: a field with shadcn/ui's look (`input.tsx`, `textarea.tsx`), or
/// with no look at all ([`appearance(false)`](Input::appearance): no border, no fill and no
/// padding, for a host that draws its own).
#[derive(IntoElement)]
pub struct Input {
    state: Entity<InputState>,
    appearance: bool,
    /// A code editor's line numbers.
    line_numbers: bool,
    label: Option<SharedString>,
    colors: InputColors,
    align: TextAlign,
    style: StyleRefinement,
}

/// Colours an [`Input`] draws its caret, selection and placeholder in, over the theme's: for a
/// host with a palette of its own (a light card in a dark app). The text itself takes the colour
/// of the text around the field.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct InputColors {
    caret: Option<Hsla>,
    selection: Option<Hsla>,
    placeholder: Option<Hsla>,
    ring: Option<Hsla>,
}

impl Input {
    pub fn new(state: &Entity<InputState>) -> Self {
        Self {
            state: state.clone(),
            appearance: true,
            line_numbers: true,
            label: None,
            colors: InputColors::default(),
            align: TextAlign::Left,
            style: StyleRefinement::default(),
        }
    }

    /// Where a one-line field's text sits while it fits: right for numbers, say. Wider than the
    /// field, it scrolls from the left as any. A textarea's text stays to the left.
    pub fn text_align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }

    /// The caret's colour (otherwise the theme's foreground).
    pub fn caret_color(mut self, color: impl Into<Hsla>) -> Self {
        self.colors.caret = Some(color.into());
        self
    }

    /// The selection's colour, drawn behind the text as given (otherwise the theme's ring at
    /// 30%).
    pub fn selection_color(mut self, color: impl Into<Hsla>) -> Self {
        self.colors.selection = Some(color.into());
        self
    }

    /// The keyboard focus ring's colour (with `appearance`), drawn as given (otherwise the
    /// theme's ring at 60%).
    pub fn focus_ring_color(mut self, color: impl Into<Hsla>) -> Self {
        self.colors.ring = Some(color.into());
        self
    }

    /// The placeholder's colour (otherwise the theme's muted foreground).
    pub fn placeholder_color(mut self, color: impl Into<Hsla>) -> Self {
        self.colors.placeholder = Some(color.into());
        self
    }

    /// Whether it draws the web's field (a border, the input fill, padding and a focus ring).
    pub fn appearance(mut self, appearance: bool) -> Self {
        self.appearance = appearance;
        self
    }

    /// Whether a code editor ([`InputState::code`]) shows its lines' numbers beside them (it does
    /// unless told not to).
    pub fn line_numbers(mut self, show: bool) -> Self {
        self.line_numbers = show;
        self
    }

    /// What it's for, to assistive technology (the label beside it, usually).
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
}

impl Styled for Input {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Input {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let bar_theme = theme.clone();
        let s = self.state.clone();
        let error = s.read(cx).error_line();
        let (focus, multiline, code, masked, empty, value, placeholder) = {
            let st = s.read(cx);
            (
                st.focus.clone(),
                st.multiline,
                st.code,
                st.masked,
                st.text.is_empty(),
                st.text.clone(),
                st.placeholder.clone(),
            )
        };
        let ring = match self.colors.ring {
            Some(color) => gpui::BoxShadow {
                color,
                ..focus_ring(cx)
            },
            None => focus_ring(cx),
        };
        let ring_radius = theme.radius_md().to_pixels(window.rem_size());
        crate::a11y::audit(
            "Input",
            if multiline {
                Role::MultilineTextInput
            } else {
                Role::TextInput
            },
            self.label.as_ref(),
        );
        let mut el = div()
            .id(ElementId::Integer(s.entity_id().as_u64()))
            .key_context(if code { CODE_CONTEXT } else { CONTEXT })
            .when(code, |d| d.font_family(theme.mono_font_family.clone()))
            .track_focus(&focus)
            .role(if multiline {
                Role::MultilineTextInput
            } else {
                Role::TextInput
            })
            .when(!masked, |d| d.aria_value(SharedString::from(value)))
            .when(empty && !placeholder.is_empty(), |d| {
                d.aria_placeholder(placeholder)
            })
            .when_some(self.label, |d, l| d.aria_label(l))
            .when_some(error, |d, (line, message)| {
                d.aria_description(SharedString::from(format!("Line {}: {message}", line + 1)))
            })
            .cursor(CursorStyle::IBeam)
            .on_action(window.listener_for(&s, InputState::backspace))
            .on_action(window.listener_for(&s, InputState::delete))
            .on_action(window.listener_for(&s, InputState::delete_word_left))
            .on_action(window.listener_for(&s, InputState::delete_word_right))
            .on_action(window.listener_for(&s, InputState::delete_to_line_start))
            .on_action(window.listener_for(&s, InputState::delete_to_line_end))
            .on_action(window.listener_for(&s, InputState::left))
            .on_action(window.listener_for(&s, InputState::right))
            .on_action(window.listener_for(&s, InputState::up))
            .on_action(window.listener_for(&s, InputState::down))
            .on_action(window.listener_for(&s, InputState::word_left))
            .on_action(window.listener_for(&s, InputState::word_right))
            .on_action(window.listener_for(&s, InputState::line_start_action))
            .on_action(window.listener_for(&s, InputState::line_end_action))
            .on_action(window.listener_for(&s, InputState::doc_start))
            .on_action(window.listener_for(&s, InputState::doc_end))
            .on_action(window.listener_for(&s, InputState::select_left))
            .on_action(window.listener_for(&s, InputState::select_right))
            .on_action(window.listener_for(&s, InputState::select_up))
            .on_action(window.listener_for(&s, InputState::select_down))
            .on_action(window.listener_for(&s, InputState::select_word_left))
            .on_action(window.listener_for(&s, InputState::select_word_right))
            .on_action(window.listener_for(&s, InputState::select_line_start))
            .on_action(window.listener_for(&s, InputState::select_line_end))
            .on_action(window.listener_for(&s, InputState::select_doc_start))
            .on_action(window.listener_for(&s, InputState::select_doc_end))
            .on_action(window.listener_for(&s, InputState::on_select_all))
            .on_action(window.listener_for(&s, InputState::copy))
            .on_action(window.listener_for(&s, InputState::cut))
            .on_action(window.listener_for(&s, InputState::paste))
            .on_action(window.listener_for(&s, InputState::undo_action))
            .on_action(window.listener_for(&s, InputState::redo_action))
            .on_action(window.listener_for(&s, InputState::enter))
            .on_action(window.listener_for(&s, InputState::new_line))
            .on_action(window.listener_for(&s, InputState::show_character_palette))
            .on_action(window.listener_for(&s, InputState::indent))
            .on_action(window.listener_for(&s, InputState::outdent))
            .on_action(window.listener_for(&s, InputState::find_open))
            .on_action(window.listener_for(&s, InputState::find_next))
            .on_action(window.listener_for(&s, InputState::find_previous))
            .on_action(window.listener_for(&s, InputState::find_close))
            .on_action(window.listener_for(&s, InputState::find_replace))
            .on_action(window.listener_for(&s, InputState::replace_all_action))
            .on_action(window.listener_for(&s, InputState::go_to_line))
            .on_action(window.listener_for(&s, InputState::toggle_comment))
            .on_action(window.listener_for(&s, InputState::toggle_soft_wrap))
            .on_mouse_down(
                MouseButton::Left,
                window.listener_for(&s, InputState::mouse_down),
            )
            .on_scroll(window.listener_for(&s, InputState::scroll_wheel))
            .flex()
            .min_w_0()
            .when(self.appearance, |d| {
                let dark = theme.mode.is_dark();
                d.w_full()
                    .px(css(12.))
                    .py(if multiline { css(8.) } else { css(4.) })
                    .when(!multiline, |d| d.min_h(css(36.)).items_center())
                    .rounded(theme.radius_md())
                    .border_1()
                    .border_color(theme.input)
                    .when(dark, |d| d.bg(theme.control.opacity(0.3)))
                    .text_size(theme.text.sm)
                    .focus_visible(move |s| s.border_color(theme.ring))
            })
            // The ring drawn just outside the field, not under its see-through fill.
            .when(
                self.appearance && crate::press::focus_visible(&focus, window),
                |d| {
                    crate::press::hold_ring(d).child(crate::press::ring_outside(
                        ring,
                        ring_radius,
                        gpui::px(1.),
                    ))
                },
            );
        el.style().refine(&self.style);
        // A code editor's find bar, over its top right while it's open.
        let find = s.read(cx).find_bar();
        let el = el.when_some(find, |el, (query, at, count, replace)| {
            let close = s.clone();
            let found = match (at, count) {
                (_, 0) => "No matches".to_string(),
                (Some(i), n) => format!("{} of {n}", i + 1),
                (None, n) => format!("{n} found"),
            };
            let t = bar_theme.clone();
            let find_row = div()
                .flex()
                .items_center()
                .gap(css(6.))
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&query)
                            .appearance(false)
                            .accessibility_label("Find in the text"),
                    ),
                )
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(t.muted_foreground)
                        .child(found),
                )
                .child(
                    crate::Press::new("gpui-core-find-close")
                        .accessibility_label("Close find")
                        .debug_selector(|| "code-find-close".into())
                        .flex_none()
                        .rounded(t.radius_sm())
                        .child(crate::Icon::new(crate::IconName::X).color(t.muted_foreground))
                        .on_click(move |_, window, cx| {
                            close.update(cx, |c, cx| c.find_close(&FindClose, window, cx))
                        }),
                );
            let replace_row = replace.map(|field| {
                let (one, all) = (s.clone(), s.clone());
                let button = |id: &'static str, label: &'static str| {
                    crate::Press::new(id)
                        .accessibility_label(label)
                        .flex_none()
                        .px(css(6.))
                        .rounded(t.radius_sm())
                        .border_1()
                        .border_color(t.border)
                        .text_xs()
                        .child(label)
                };
                div()
                    .flex()
                    .items_center()
                    .gap(css(6.))
                    .pt(css(4.))
                    .mt(css(2.))
                    .border_t_1()
                    .border_color(t.border)
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&field)
                                .appearance(false)
                                .accessibility_label("Replace with"),
                        ),
                    )
                    .child(
                        button("gpui-core-replace", "Replace")
                            .debug_selector(|| "code-replace".into())
                            .on_click(move |_, window, cx| {
                                one.update(cx, |c, cx| c.replace_one(window, cx))
                            }),
                    )
                    .child(
                        button("gpui-core-replace-all", "Replace All")
                            .debug_selector(|| "code-replace-all".into())
                            .on_click(move |_, window, cx| {
                                all.update(cx, |c, cx| c.replace_all(window, cx))
                            }),
                    )
            });
            el.relative().child(
                bar(&bar_theme, "gpui-core-find", FIND_CONTEXT)
                    .debug_selector(|| "code-find".into())
                    .w(css(if replace_row.is_some() { 340. } else { 280. }))
                    .flex_col()
                    .child(find_row)
                    .children(replace_row),
            )
        });
        // Its go-to-line bar, in the same place.
        let goto = s.read(cx).goto.as_ref().map(|g| g.field.clone());
        let el = el.when_some(goto, |el, field| {
            el.relative().child(
                bar(&bar_theme, "gpui-core-goto", GOTO_CONTEXT)
                    .debug_selector(|| "code-goto".into())
                    .w(css(240.))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&field)
                                .appearance(false)
                                .accessibility_label("Go to line"),
                        ),
                    ),
            )
        });
        el.child(TextBox {
            state: s,
            colors: self.colors,
            align: self.align,
            gutter: code && self.line_numbers,
        })
    }
}

/// The text, the selection and the caret, laid out to the width it's given.
struct TextBox {
    state: Entity<InputState>,
    colors: InputColors,
    align: TextAlign,
    /// A code editor's line numbers, in a column before the text.
    gutter: bool,
}

impl IntoElement for TextBox {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

struct Prepaint {
    /// Where each line of the layout is drawn.
    origins: Vec<Point<Pixels>>,
    /// The lines in view: the only ones painted.
    shown: Range<usize>,
    /// The text's own bounds (past a code editor's line numbers).
    text_bounds: Bounds<Pixels>,
    /// The line numbers in view, where they're drawn, and the caret's line's.
    numbers: Vec<(Point<Pixels>, ShapedLine, bool)>,
    /// The line marked wrong, in view: its band, and its message and where that's drawn.
    error: Option<(Bounds<Pixels>, Point<Pixels>, ShapedLine)>,
    /// The find bar's matches in view (the current one is the selection).
    matches: Vec<Bounds<Pixels>>,
    selection: Vec<Bounds<Pixels>>,
    caret: Option<Bounds<Pixels>>,
    /// A code editor's lines in view, shaped, and where each is drawn (the others' lines are
    /// the state's, at `origins`).
    painted: Vec<(Point<Pixels>, std::rc::Rc<WrappedLine>)>,
    /// A code editor's current line: a band across it while nothing is selected.
    current: Option<Bounds<Pixels>>,
}

/// The shown text's runs: the placeholder, or the text in its code colours (if it has them)
/// with any marked (composing) part underlined.
fn runs_for(
    state: &InputState,
    shown: &str,
    color: Hsla,
    placeholder: Hsla,
    font: gpui::Font,
    spans: Option<&crate::text::Highlights>,
) -> (String, Vec<TextRun>) {
    let run = |len, color| TextRun {
        len,
        font: font.clone(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    if shown.is_empty() {
        let p = state.placeholder.to_string();
        let len = p.len();
        return (p, vec![run(len, placeholder)]);
    }
    // The spans that can be taken: in order, apart, inside the text and on characters' edges
    // (a host's highlighter isn't trusted to be).
    let mut styled: Vec<(Range<usize>, gpui::HighlightStyle)> = Vec::new();
    if let Some(spans) = spans.filter(|_| !state.masked) {
        let mut at = 0;
        for (r, style) in spans {
            if r.start >= at
                && r.start < r.end
                && r.end <= shown.len()
                && shown.is_char_boundary(r.start)
                && shown.is_char_boundary(r.end)
            {
                styled.push((r.clone(), *style));
                at = r.end;
            }
        }
    }
    let marked = state
        .marked
        .as_ref()
        .filter(|_| !state.masked)
        .map(|m| state.to_shown(m.start)..state.to_shown(m.end));
    // Where a run starts or ends: a span's edges and the marked part's.
    let mut cuts: Vec<usize> = vec![0, shown.len()];
    for (r, _) in &styled {
        cuts.extend([r.start, r.end]);
    }
    if let Some(m) = &marked {
        cuts.extend([m.start, m.end]);
    }
    cuts.retain(|c| *c <= shown.len());
    cuts.sort_unstable();
    cuts.dedup();
    let mut runs = Vec::with_capacity(cuts.len());
    let mut span = styled.iter().peekable();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        while span.peek().is_some_and(|(r, _)| r.end <= a) {
            span.next();
        }
        let style = span
            .peek()
            .filter(|(r, _)| r.start <= a && b <= r.end)
            .map(|(_, s)| *s);
        let mut r = run(b - a, style.and_then(|s| s.color).unwrap_or(color));
        if let Some(s) = style {
            if let Some(w) = s.font_weight {
                r.font.weight = w;
            }
            if let Some(st) = s.font_style {
                r.font.style = st;
            }
        }
        if marked.as_ref().is_some_and(|m| m.start <= a && b <= m.end) {
            r.underline = Some(UnderlineStyle {
                color: Some(color),
                thickness: px(1.),
                wavy: false,
            });
        }
        runs.push(r);
    }
    (shown.to_string(), runs)
}

/// Splits `text` and its runs at line breaks: one line's text and runs each, with where it starts.
fn split_lines(text: &str, runs: &[TextRun]) -> Vec<(usize, String, Vec<TextRun>)> {
    let mut out = Vec::new();
    let mut start = 0;
    for line in text.split('\n') {
        let end = start + line.len();
        let mut lr = Vec::new();
        let mut at = 0;
        for r in runs {
            let (rs, re) = (at, at + r.len);
            at = re;
            let (s, e) = (rs.max(start), re.min(end));
            if s < e {
                lr.push(TextRun {
                    len: e - s,
                    ..r.clone()
                });
            }
        }
        out.push((start, line.to_string(), lr));
        start = end + 1;
    }
    out
}

impl Element for TextBox {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let state = self.state.clone();
        let (multiline, rows) = {
            let s = state.read(cx);
            (s.multiline, s.rows)
        };
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.min_size.width = px(0.).into();
        style.flex_grow = 1.;
        style.flex_shrink = 1.;
        let line_height = window.line_height();
        if !multiline {
            style.size.height = line_height.into();
            return (window.request_layout(style, [], cx), ());
        }
        // A code editor fills the height its host gives it, at least a line.
        if state.read(cx).code {
            style.size.height = relative(1.).into();
            style.min_size.height = line_height.into();
            return (window.request_layout(style, [], cx), ());
        }
        // A textarea is as tall as its wrapped text, from its fewest rows to its most.
        let text_style = window.text_style();
        let id = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.or(match available.width {
                AvailableSpace::Definite(w) => Some(w),
                _ => None,
            });
            let font_size = text_style.font_size.to_pixels(window.rem_size());
            let lh = text_style.line_height_in_pixels(window.rem_size());
            let s = state.read(cx);
            let shown = s.shown();
            let (text, mut runs) = runs_for(
                s,
                &shown,
                text_style.color,
                text_style.color,
                text_style.font(),
                None,
            );
            crate::text::italic::italic_runs(&mut runs, window.text_system());
            let mut n = 0usize;
            for (_, line, lr) in split_lines(&text, &runs) {
                let shaped = window
                    .text_system()
                    .shape_text(line.into(), font_size, &lr, width, None)
                    .map(|v| {
                        v.iter()
                            .map(|l| l.wrap_boundaries().len() + 1)
                            .sum::<usize>()
                    })
                    .unwrap_or(1);
                n += shaped.max(1);
            }
            let rows = n.clamp(s.rows.0, s.rows.1);
            size(width.unwrap_or(px(0.)), lh * rows as f32)
        });
        let _ = rows;
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepaint {
        let theme = cx.theme().clone();
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let lh = window.line_height();
        let focused = self.state.read(cx).focus.is_focused(window);
        let colors = self.colors;
        let align = self.align;
        // A code editor's line numbers: a column wide enough for the last one's digits (two at
        // least), and a little room before the text.
        let gutter = self.gutter.then(|| {
            let s = self.state.read(cx);
            let digits = if s.code_laid() {
                s.code_layout.lines(&s.text, s.version).count()
            } else {
                s.text.matches('\n').count() + 1
            };
            let digits = digits.to_string().len().max(2);
            let zero = window.text_system().shape_line(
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
            );
            zero.width * digits as f32 + rems(14. / 15.).to_pixels(window.rem_size())
        });
        let all = bounds;
        let bounds = match gutter {
            Some(w) => Bounds::from_corners(
                point((bounds.left() + w).min(bounds.right()), bounds.top()),
                bounds.bottom_right(),
            ),
            None => bounds,
        };
        if self.state.read(cx).code_laid() {
            return self.prepaint_code(all, bounds, gutter.is_some(), window, cx);
        }
        self.state.update(cx, |s, cx| {
            let shown = s.shown();
            s.request_highlight(cx);
            let spans = s
                .highlighter
                .as_ref()
                .and(s.highlights.as_ref())
                .filter(|_| s.highlighted.is_some());
            let (text, mut runs) = runs_for(
                s,
                &shown,
                style.color,
                colors.placeholder.unwrap_or(theme.muted_foreground),
                style.font(),
                spans,
            );
            crate::text::italic::italic_runs(&mut runs, window.text_system());
            // A code editor's lines don't wrap.
            let wrap = (s.multiline && !s.code).then_some(bounds.size.width);
            let mut lines = Vec::new();
            for (start, line, lr) in split_lines(&text, &runs) {
                if let Ok(mut shaped) =
                    window
                        .text_system()
                        .shape_text(line.into(), font_size, &lr, wrap, None)
                    && let Some(l) = shaped.pop()
                {
                    lines.push((start, l));
                }
            }
            // A one-line field's text where its alignment puts it, while it fits; past that it
            // scrolls from the left, as any.
            let room = bounds.size.width - CARET_ROOM;
            let dx = match (s.multiline, lines.first()) {
                (false, Some((_, l))) => match align {
                    TextAlign::Left => px(0.),
                    TextAlign::Center => ((room - l.width()) / 2.).max(px(0.)),
                    TextAlign::Right => (room - l.width()).max(px(0.)),
                },
                _ => px(0.),
            };
            s.layout = Layout {
                lines,
                line_height: lh,
                bounds,
                dx,
            };
            // The caret is followed when it or the text moved, or the field changed size; a
            // scroll of the wheel is kept, inside the text.
            let now = (s.selected.clone(), s.text.len(), bounds.size);
            if !s.multiline || s.followed.as_ref() != Some(&now) {
                s.scroll_to_cursor();
                s.followed = Some(now);
            } else {
                s.keep_scroll_inside();
            }
        });
        let s = self.state.read(cx);
        let origin = bounds.origin - s.scroll;
        let mut y = px(0.);
        let mut origins = Vec::new();
        // Only the lines in view are painted: a long file costs what shows.
        let seen = window.content_mask().bounds.intersect(&all);
        let (mut first, mut last) = (usize::MAX, 0);
        for (i, (_, l)) in s.layout.lines.iter().enumerate() {
            let at = origin + point(s.layout.dx, y);
            let h = l.size(lh).height;
            if at.y + h >= seen.top() && at.y <= seen.bottom() {
                first = first.min(i);
                last = i + 1;
            }
            origins.push(at);
            y += h;
        }
        let shown = if first <= last { first..last } else { 0..0 };
        let error_line = s.error_line();
        // The find bar's matches on the lines in view.
        let mut matches = Vec::new();
        if let Some(f) = s
            .find
            .as_ref()
            .filter(|f| f.open && f.for_version == s.version)
        {
            let from = s
                .layout
                .lines
                .get(shown.start)
                .map_or(0, |(start, _)| *start);
            let to = s
                .layout
                .lines
                .get(shown.end.saturating_sub(1))
                .map_or(0, |(start, l)| start + l.len());
            for r in f.matches.iter().filter(|r| r.end >= from && r.start <= to) {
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
            if !shown.contains(line) {
                return None;
            }
            let at = *origins.get(*line)?;
            let width = s.layout.lines.get(*line).map_or(px(0.), |(_, l)| l.width());
            let band = Bounds::new(point(bounds.left(), at.y), size(bounds.size.width, lh));
            let gap = rems(24. / 15.).to_pixels(window.rem_size());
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
            Some((band, point(at.x + width + gap, at.y), shaped))
        });
        let numbers = if gutter.is_some() {
            let caret_line = s.text[..s.cursor().min(s.text.len())].matches('\n').count();
            let muted = theme.muted_foreground;
            let wrong = error_line.as_ref().map(|(l, _)| *l);
            shown
                .clone()
                .map(|i| {
                    let n = (i + 1).to_string();
                    let on = i == caret_line;
                    let shaped = window.text_system().shape_line(
                        n.clone().into(),
                        font_size,
                        &[TextRun {
                            len: n.len(),
                            font: style.font(),
                            color: if wrong == Some(i) {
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
                    let pad = rems(8. / 15.).to_pixels(window.rem_size());
                    let x = bounds.left() - pad - shaped.width;
                    (point(x, origins[i].y), shaped, on)
                })
                .collect()
        } else {
            Vec::new()
        };
        let empty = s.text.is_empty();
        // The selection: a band per row it covers.
        let mut selection = Vec::new();
        if !s.selected.is_empty() && !empty {
            let (a, b) = (
                s.position_for(s.selected.start),
                s.position_for(s.selected.end),
            );
            if let (Some(a), Some(b)) = (a, b) {
                let right = bounds.size.width.max(px(4.)) + s.scroll.x;
                let mut row = a.y;
                while row <= b.y + px(0.5) {
                    let x0 = if row == a.y { a.x } else { px(0.) };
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
        let caret = (focused && s.selected.is_empty())
            .then(|| s.position_for(s.cursor()))
            .flatten()
            .map(|p| Bounds::new(origin + p, size(px(1.5), lh)));
        Prepaint {
            origins,
            shown,
            text_bounds: bounds,
            numbers,
            error,
            matches,
            selection,
            caret,
            painted: Vec::new(),
            current: None,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        p: &mut Prepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let theme = cx.theme().clone();
        let focus = self.state.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.state.clone()),
            cx,
        );
        let lh = window.line_height();
        // A code editor's line numbers, in their column, scrolled with the text.
        let column =
            Bounds::from_corners(bounds.origin, point(p.text_bounds.left(), bounds.bottom()));
        let numbers = std::mem::take(&mut p.numbers);
        window.with_content_mask(Some(gpui::ContentMask { bounds: column }), |window| {
            for (at, n, _) in numbers {
                let _ = n.paint(at, lh, TextAlign::Left, None, window, cx);
            }
        });
        // The text is clipped to the field, with three pixels' room either side for ink that
        // reaches past a glyph's advance (an emoji, a wide character on a narrow row); a code
        // editor's stops at its line numbers.
        let ink = rems(3. / 15.).to_pixels(window.rem_size());
        let text = p.text_bounds;
        let left = if self.gutter {
            text.left()
        } else {
            bounds.left() - ink
        };
        let clip = Bounds::from_corners(
            point(left, bounds.top()),
            point(bounds.right() + ink, bounds.bottom()),
        );
        // A code editor's current line, across its numbers and its text.
        if let Some(band) = p.current.take() {
            let mask = Bounds::from_corners(bounds.origin, bounds.bottom_right());
            window.with_content_mask(Some(gpui::ContentMask { bounds: mask }), |window| {
                window.paint_quad(fill(band, theme.foreground.opacity(0.045)));
            });
        }
        window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
            if let Some((band, _, _)) = &p.error {
                window.paint_quad(fill(*band, theme.destructive.opacity(0.14)));
            }
            for m in p.matches.drain(..) {
                window.paint_quad(fill(m, theme.attention.opacity(0.3)));
            }
            for b in p.selection.drain(..) {
                window.paint_quad(fill(b, self.colors.selection.unwrap_or(theme.selection())));
            }
            // The shaped lines stay with the state (the pointer and the input method read
            // them between draws); they're borrowed out of it to paint.
            let lines = self
                .state
                .update(cx, |s, _| std::mem::take(&mut s.layout.lines));
            for i in p.shown.clone() {
                if let (Some(origin), Some((_, line))) = (p.origins.get(i), lines.get(i)) {
                    let _ = line.paint(*origin, lh, TextAlign::Left, None, window, cx);
                }
            }
            self.state.update(cx, |s, _| s.layout.lines = lines);
            for (origin, line) in p.painted.drain(..) {
                let _ = line.paint(origin, lh, TextAlign::Left, None, window, cx);
            }
            if let Some((_, at, message)) = p.error.take() {
                let _ = message.paint(at, lh, TextAlign::Left, None, window, cx);
            }
            if let Some(c) = p.caret.take() {
                window.paint_quad(fill(c, self.colors.caret.unwrap_or(theme.foreground)));
            }
        });
        // A drag that leaves the field keeps selecting until the button is let go.
        if self.state.read(cx).selecting {
            let s = self.state.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && e.pressed_button == Some(MouseButton::Left) {
                    s.update(cx, |s, cx| s.mouse_drag(e.position, cx));
                }
            });
            let s = self.state.clone();
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble {
                    s.update(cx, |s, cx| {
                        if s.selecting {
                            s.selecting = false;
                            cx.notify();
                        }
                    });
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui::{
        AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement, Modifiers,
        ParentElement as _, Pixels, Point, Render, Styled as _, TestAppContext, VisualTestContext,
        Window, div, point, px,
    };

    use crate::{Input, InputGroup, InputOtp, InputOtpState, InputState, Root};

    thread_local! {
        /// How many times a press has asked for the on-screen keyboard.
        pub(crate) static KEYBOARD_REQUESTS: Cell<usize> = const { Cell::new(0) };
    }

    /// A field, a group with a text addon, and a one-time code, one under another.
    struct Form {
        field: Entity<InputState>,
        site: Entity<InputState>,
        code: Entity<InputOtpState>,
    }

    impl Render for Form {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .p(px(10.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    div()
                        .w(px(240.))
                        .debug_selector(|| "field".into())
                        .child(Input::new(&self.field)),
                )
                .child(
                    div()
                        .w(px(240.))
                        .child(InputGroup::new(&self.site).leading_text("https://")),
                )
                .child(div().w(px(320.)).child(InputOtp::new(&self.code)))
        }
    }

    fn open(cx: &mut TestAppContext) -> (Entity<Form>, VisualTestContext) {
        cx.update(crate::init);
        let made = std::rc::Rc::new(std::cell::RefCell::new(None));
        let m = made.clone();
        let (_, vcx) = cx.add_window_view(move |window, cx| {
            let form = cx.new(|cx| Form {
                field: cx.new(|cx| InputState::new(window, cx)),
                site: cx.new(|cx| InputState::new(window, cx)),
                code: cx.new(|cx| InputOtpState::new(window, cx)),
            });
            *m.borrow_mut() = Some(form.clone());
            Root::new(form, window, cx)
        });
        vcx.update(|window, _| window.activate_window());
        vcx.run_until_parked();
        let window = gpui::VisualContext::window_handle(vcx);
        let form = made.borrow().clone().unwrap();
        KEYBOARD_REQUESTS.with(|n| n.set(0));
        (form, VisualTestContext::from_window(window, cx))
    }

    fn bounds(vcx: &mut VisualTestContext, name: String) -> Bounds<Pixels> {
        let name: &'static str = Box::leak(name.into_boxed_str());
        vcx.debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} drawn"))
    }

    /// Taps at `at`: how many times that asked for the keyboard.
    fn tap(vcx: &mut VisualTestContext, at: Point<Pixels>) -> usize {
        let before = KEYBOARD_REQUESTS.with(|n| n.get());
        vcx.simulate_click(at, Modifiers::none());
        vcx.run_until_parked();
        KEYBOARD_REQUESTS.with(|n| n.get()) - before
    }

    #[gpui::test]
    fn every_tap_on_a_field_asks_for_the_keyboard_focused_or_not(cx: &mut TestAppContext) {
        let (form, mut vcx) = open(cx);
        let field = form.read_with(&vcx, |f, _| f.field.clone());
        let b = bounds(&mut vcx, "field".into());
        // The first tap focuses it and asks.
        assert_eq!(tap(&mut vcx, b.center()), 1);
        assert!(vcx.update(|window, cx| field.read(cx).is_focused(window)));
        // Tapped again with the focus kept (the keyboard swiped away meanwhile): it asks again,
        // as taking the focus anew, which raises a keyboard, doesn't happen.
        assert_eq!(tap(&mut vcx, b.center()), 1);
        // On its padding, by its edge.
        assert_eq!(tap(&mut vcx, point(b.left() + px(2.), b.center().y)), 1);
        // Away from every field: no.
        assert_eq!(tap(&mut vcx, point(px(400.), px(2.))), 0);
    }

    #[gpui::test]
    fn a_tap_on_a_groups_addon_asks_for_the_keyboard(cx: &mut TestAppContext) {
        let (form, mut vcx) = open(cx);
        let id = form.read_with(&vcx, |f, _| f.site.entity_id().as_u64());
        let at = bounds(&mut vcx, format!("input-group-leading-{id}")).center();
        assert_eq!(tap(&mut vcx, at), 1);
        assert_eq!(tap(&mut vcx, at), 1, "not asked again with the focus kept");
    }

    #[gpui::test]
    fn every_tap_on_a_one_time_code_asks_for_the_keyboard(cx: &mut TestAppContext) {
        let (form, mut vcx) = open(cx);
        let id = form.read_with(&vcx, |f, _| f.code.entity_id().as_u64());
        let at = bounds(&mut vcx, format!("otp-slot-{id}-2")).center();
        assert_eq!(tap(&mut vcx, at), 1);
        assert_eq!(tap(&mut vcx, at), 1, "not asked again with the focus kept");
    }
}

#[cfg(test)]
mod code_tests {
    use gpui::{
        AppContext as _, ClipboardItem, Context, Entity, IntoElement, ParentElement as _, Render,
        Styled as _, TestAppContext, VisualTestContext, Window, div, px,
    };

    use crate::{Input, InputState, Root};

    struct Editor {
        code: Entity<InputState>,
    }

    impl Render for Editor {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                div()
                    .w(px(600.))
                    .h(px(300.))
                    .child(Input::new(&self.code).size_full()),
            )
        }
    }

    /// A code editor with `text`, focused, its caret at the start.
    fn editor<'a>(
        cx: &'a mut TestAppContext,
        text: &str,
        setup: impl FnOnce(InputState) -> InputState + 'static,
    ) -> (Entity<InputState>, &'a mut VisualTestContext) {
        cx.update(crate::init);
        let text = text.to_string();
        let made = std::rc::Rc::new(std::cell::RefCell::new(None));
        let m = made.clone();
        let (_, vcx) = cx.add_window_view(move |window, cx| {
            let code = cx.new(|cx| setup(InputState::code(window, cx).default_value(text)));
            *m.borrow_mut() = Some(code.clone());
            let editor = cx.new(|_| Editor { code });
            Root::new(editor, window, cx)
        });
        vcx.update(|window, _| window.activate_window());
        vcx.run_until_parked();
        let code = made.borrow().clone().unwrap();
        vcx.update(|window, cx| code.update(cx, |c, cx| c.focus(window, cx)));
        vcx.run_until_parked();
        (code, vcx)
    }

    fn value(code: &Entity<InputState>, vcx: &mut VisualTestContext) -> String {
        code.read_with(vcx, |c, _| c.value().to_string())
    }

    #[gpui::test]
    fn command_slash_comments_the_lines_and_takes_it_off_again(cx: &mut TestAppContext) {
        let (code, vcx) = editor(cx, "fn a() {\n    one();\n\n    two();\n}", |s| {
            s.line_comment("//")
        });
        // The two calls and the blank line between them.
        code.update(vcx, |c, cx| c.select(13..32, cx));
        vcx.dispatch_action(super::ToggleComment);
        assert_eq!(
            value(&code, vcx),
            "fn a() {\n    // one();\n\n    // two();\n}"
        );
        vcx.dispatch_action(super::ToggleComment);
        assert_eq!(value(&code, vcx), "fn a() {\n    one();\n\n    two();\n}");
        // Each a step of its own to undo.
        vcx.dispatch_action(super::ToggleComment);
        vcx.dispatch_action(super::Undo);
        assert_eq!(value(&code, vcx), "fn a() {\n    one();\n\n    two();\n}");
        // A caret's line, at its indent; a line already commented is uncommented.
        code.update(vcx, |c, cx| c.select(0..0, cx));
        vcx.dispatch_action(super::ToggleComment);
        assert_eq!(
            value(&code, vcx),
            "// fn a() {\n    one();\n\n    two();\n}"
        );
    }

    #[gpui::test]
    fn without_a_comment_token_command_slash_does_nothing(cx: &mut TestAppContext) {
        let (code, vcx) = editor(cx, "plain text", |s| s);
        vcx.dispatch_action(super::ToggleComment);
        assert_eq!(value(&code, vcx), "plain text");
    }

    #[gpui::test]
    fn replace_all_is_one_step_to_undo(cx: &mut TestAppContext) {
        let (code, vcx) = editor(cx, "let a = 1;\nlet b = a + a;", |s| s);
        vcx.dispatch_action(super::FindReplace);
        let (query, replace) = code.read_with(vcx, |c, _| {
            let f = c.find.as_ref().expect("the find bar");
            (f.query.clone(), f.replace.clone())
        });
        assert!(
            code.read_with(vcx, |c, _| c.find_bar().and_then(|b| b.3).is_some()),
            "the replace row shows"
        );
        vcx.update(|window, cx| {
            query.update(cx, |q, cx| q.set_value("a", window, cx));
            replace.update(cx, |r, cx| r.set_value("total", window, cx));
        });
        // set_value isn't an edit, so the matches are found when asked.
        code.update_in(vcx, |c, window, cx| c.replace_all(window, cx));
        assert_eq!(value(&code, vcx), "let total = 1;\nlet b = total + total;");
        vcx.update(|window, cx| code.update(cx, |c, cx| c.focus(window, cx)));
        vcx.dispatch_action(super::Undo);
        assert_eq!(value(&code, vcx), "let a = 1;\nlet b = a + a;");
    }

    #[gpui::test]
    fn replace_takes_the_selected_match_and_moves_on(cx: &mut TestAppContext) {
        let (code, vcx) = editor(cx, "x x x", |s| s);
        vcx.dispatch_action(super::FindReplace);
        let (query, replace) = code.read_with(vcx, |c, _| {
            let f = c.find.as_ref().unwrap();
            (f.query.clone(), f.replace.clone())
        });
        vcx.update(|window, cx| {
            query.update(cx, |q, cx| q.set_value("x", window, cx));
            replace.update(cx, |r, cx| r.set_value("yy", window, cx));
        });
        code.update(vcx, |c, cx| c.select(2..3, cx));
        code.update_in(vcx, |c, window, cx| c.replace_one(window, cx));
        assert_eq!(value(&code, vcx), "x yy x");
        assert_eq!(
            code.read_with(vcx, |c, _| c.selection()),
            5..6,
            "the next match is selected"
        );
    }

    #[gpui::test]
    fn go_to_puts_the_caret_on_the_line_and_says_where_it_is(cx: &mut TestAppContext) {
        let text: String = (1..=200).map(|i| format!("line {i}\n")).collect();
        let (code, vcx) = editor(cx, &text, |s| s);
        assert_eq!(code.read_with(vcx, |c, _| c.cursor_position()), (0, 0));
        code.update_in(vcx, |c, window, cx| c.go_to(149, 3, window, cx));
        vcx.run_until_parked();
        assert_eq!(code.read_with(vcx, |c, _| c.cursor_position()), (149, 3));
        // Past the end of the line, and of the text: kept inside.
        code.update_in(vcx, |c, window, cx| c.go_to(9, 99, window, cx));
        assert_eq!(code.read_with(vcx, |c, _| c.cursor_position()), (9, 7));
        code.update_in(vcx, |c, window, cx| c.go_to(9999, 0, window, cx));
        assert_eq!(code.read_with(vcx, |c, _| c.cursor_position()), (200, 0));
        // The bar: ⌃G, a line and a column, Enter.
        vcx.dispatch_action(super::GoToLine);
        let field = code
            .read_with(vcx, |c, _| c.goto.as_ref().map(|g| g.field.clone()))
            .expect("the bar");
        vcx.update(|window, cx| field.update(cx, |f, cx| f.set_value("12:4", window, cx)));
        field.update(vcx, |_, cx| {
            cx.emit(super::InputEvent::PressEnter { secondary: false })
        });
        vcx.run_until_parked();
        assert_eq!(code.read_with(vcx, |c, _| c.cursor_position()), (11, 3));
        assert!(
            code.read_with(vcx, |c, _| c.goto.is_none()),
            "the bar closed"
        );
        assert_eq!(super::parse_line_column(" 7 "), Some((6, 0)));
        assert_eq!(super::parse_line_column("x"), None);
    }

    #[gpui::test]
    fn read_only_text_copies_but_never_changes(cx: &mut TestAppContext) {
        let (code, vcx) = editor(cx, "keep me", |s| s.read_only(true));
        vcx.simulate_input("x");
        vcx.dispatch_action(super::Backspace);
        vcx.write_to_clipboard(ClipboardItem::new_string("pasted".into()));
        vcx.dispatch_action(super::Paste);
        vcx.dispatch_action(super::Enter);
        vcx.dispatch_action(super::Indent);
        assert_eq!(value(&code, vcx), "keep me");
        code.update(vcx, |c, cx| c.select(0..4, cx));
        vcx.dispatch_action(super::Cut);
        assert_eq!(value(&code, vcx), "keep me", "cut only copies");
        vcx.dispatch_action(super::Copy);
        assert_eq!(
            vcx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some("keep")
        );
        // Made editable again.
        code.update(vcx, |c, cx| c.set_read_only(false, cx));
        code.update(vcx, |c, cx| c.select(0..0, cx));
        vcx.simulate_input("x");
        assert_eq!(value(&code, vcx), "xkeep me");
    }

    #[gpui::test]
    fn option_z_wraps_long_lines(cx: &mut TestAppContext) {
        let (code, vcx) = editor(cx, "short", |s| s);
        assert!(!code.read_with(vcx, |c, _| c.soft_wrap()));
        vcx.dispatch_action(super::ToggleSoftWrap);
        assert!(code.read_with(vcx, |c, _| c.soft_wrap()));
        vcx.dispatch_action(super::ToggleSoftWrap);
        assert!(!code.read_with(vcx, |c, _| c.soft_wrap()));
    }

    #[gpui::test]
    fn enter_indents_after_a_line_that_opens_a_block(cx: &mut TestAppContext) {
        let (code, vcx) = editor(cx, "    if x {}", |s| s);
        code.update(vcx, |c, cx| c.select(10..10, cx));
        vcx.dispatch_action(super::Enter);
        assert_eq!(value(&code, vcx), "    if x {\n      \n    }");
        assert_eq!(code.read_with(vcx, |c, _| c.cursor_position()), (1, 6));
        // After a colon in Python, one more; after a plain line, the same.
        let plain: crate::text::HighlightFn = std::sync::Arc::new(|_: &str, _: &str| Vec::new());
        let (code, vcx) = editor(cx, "def f():", move |s| s.highlight(plain, "python"));
        code.update(vcx, |c, cx| c.select(8..8, cx));
        code.update(vcx, |c, _| c.set_indent("    ".into()));
        vcx.dispatch_action(super::Enter);
        vcx.simulate_input("x");
        vcx.dispatch_action(super::Enter);
        assert_eq!(value(&code, vcx), "def f():\n    x\n    ");
        // Tab puts in the host's unit.
        vcx.dispatch_action(super::Indent);
        assert_eq!(value(&code, vcx), "def f():\n    x\n        ");
        // In YAML a colon ends a key: no more than the line had.
        let (code, vcx) = editor(cx, "rules:", |s| s);
        code.update(vcx, |c, cx| c.select(6..6, cx));
        vcx.dispatch_action(super::Enter);
        assert_eq!(value(&code, vcx), "rules:\n");
    }

    #[gpui::test]
    fn a_long_file_paints_only_the_lines_in_view(cx: &mut TestAppContext) {
        let text: String = (0..5_000).map(|i| format!("let x{i} = {i};\n")).collect();
        let (code, vcx) = editor(cx, &text, |s| s);
        super::code::PAINTED.with(|n| n.set(0));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let painted = super::code::PAINTED.with(|n| n.get());
        assert!(
            painted > 0 && painted < 100,
            "{painted} lines painted of 5,000"
        );
        // Far down, the same.
        code.update_in(vcx, |c, window, cx| c.go_to(4_000, 0, window, cx));
        super::code::PAINTED.with(|n| n.set(0));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let painted = super::code::PAINTED.with(|n| n.get());
        assert!(
            painted > 0 && painted < 100,
            "{painted} lines painted at line 4,000"
        );
        assert_eq!(code.read_with(vcx, |c, _| c.cursor_position()), (4_000, 0));
    }

    #[gpui::test]
    fn colours_move_with_an_edit_until_worked_out_again(cx: &mut TestAppContext) {
        let mut spans: crate::text::Highlights = vec![
            (0..3, gpui::HighlightStyle::default()),
            (4..7, gpui::HighlightStyle::default()),
            (8..11, gpui::HighlightStyle::default()),
        ];
        let _ = cx;
        // Two bytes typed inside the second: it grows; the third moves; the first stays.
        super::code::shift(&mut spans, 5, 0, 2);
        assert_eq!(
            spans.iter().map(|(r, _)| r.clone()).collect::<Vec<_>>(),
            [0..3, 4..9, 10..13]
        );
        // A deletion across the first's end and the second's start: both go.
        super::code::shift(&mut spans, 2, 3, 0);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].0, 7..10);
    }
}
