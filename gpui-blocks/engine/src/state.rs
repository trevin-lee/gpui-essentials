// Changed in Trevin Lee's fork (2026): host hooks, the toggle chevron, block motion, touch
// selection, the host's image loader.
//! `BlockEditorState`: the entity around [`BlockEditorModel`] (design §6).

use super::input_rule::RuleKind;
use std::sync::Arc;
use std::{cell::RefCell, ops::Range, rc::Rc};

use gpui::{
    App, AppContext, Bounds, ClipboardItem, Context, Entity, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, KeyBinding, Pixels, Point, SharedString, Subscription, UTF16Selection,
    Window, actions,
};

use super::{
    command::{CommandError, EditorCommand},
    editor::BlockEditorModel,
    frame::FrameLayout,
    id::BlockId,
    kind::BlockKind,
    marks::MarkKind,
    position::BlockPosition,
    projection::{Snapshot, SnapshotCache},
    selection::BlockSelection,
    style::BlockEditorStyle,
    transaction::EditOrigin,
};
use crate::support::BlinkCursor;

pub(crate) const CONTEXT: &str = "BlockEditor";

/// A host's image loader: a picture's address to the image to draw.
pub type ImageSourceFn =
    std::sync::Arc<dyn Fn(&gpui::SharedUri) -> gpui::ImageSource + Send + Sync>;
/// A host's syntax highlighter: a code block's language (the first word of its fence's info,
/// possibly empty) and its code to the styles of byte ranges of the code, sorted. Without one,
/// code blocks are drawn uncoloured.
pub type CodeHighlightFn =
    std::sync::Arc<dyn Fn(&str, &str) -> Vec<(Range<usize>, gpui::HighlightStyle)> + Send + Sync>;

/// A code block's highlights, kept until its code, its language or the highlighter changes.
pub(crate) type HighlightCache = Rc<RefCell<std::collections::HashMap<BlockId, CachedHighlights>>>;

pub(crate) struct CachedHighlights {
    highlighter: CodeHighlightFn,
    lang: String,
    code: String,
    pub(crate) styles: Rc<[(Range<usize>, gpui::HighlightStyle)]>,
}

/// How far, in points, a long-pressed finger moves before it lifts the block under it.
pub(crate) const TOUCH_LIFT: f32 = 8.;

/// Side of the whole-table corner handle, in px.
pub(crate) const TABLE_HANDLE_SIZE: f32 = 14.;
/// How far the handle sits up and left of the table frame's corner; the
/// rest overlaps the corner cell's padding, which has no text.
pub(crate) const TABLE_HANDLE_OUTSET: f32 = 8.;

actions!(
    block_editor,
    [
        Backspace,
        Delete,
        Enter,
        StructuralEnter,
        MoveLeft,
        MoveRight,
        MoveUp,
        MoveDown,
        MoveHome,
        MoveEnd,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectHome,
        SelectEnd,
        MoveDocStart,
        MoveDocEnd,
        SelectDocStart,
        SelectDocEnd,
        SelectAll,
        MoveWordLeft,
        MoveWordRight,
        SelectWordLeft,
        SelectWordRight,
        Undo,
        Redo,
        ToggleBold,
        ToggleItalic,
        EditLink,
        SoftBreak,
        ExitBlock,
        ToggleCode,
        NormalText,
        TableInsertColumnLeft,
        TableInsertColumnRight,
        TableInsertRowAbove,
        TableInsertRowBelow,
        TableDeleteLine,
        CloseTableMenu,
        Indent,
        Outdent,
        Copy,
        Cut,
        Paste,
        PastePlain,
        DeleteWordLeft,
        DeleteWordRight,
        DeleteToLineStart,
        DeleteToLineEnd,
        MoveParagraphStart,
        MoveParagraphEnd,
        SelectParagraphStart,
        SelectParagraphEnd,
        /// Copies the caret's block, or the selected blocks, right after them (⌘D).
        DuplicateBlocks,
        /// Selects the caret's block whole, as Notion's Esc does: ↑ and ↓ then move the
        /// selection from block to block, ⇧↑ and ⇧↓ extend it, and Enter goes back into the
        /// text. With blocks selected already, Esc is the app's.
        SelectBlock,
        /// Picks the selected blocks up to move them with the arrow keys (Space).
        PickUpBlocks,
        /// Underlines the selection, or takes the underline off (⌘U).
        ToggleUnderline,
        /// Strikes the selection through, or takes the line off (⌘⇧S).
        ToggleStrikethrough,
        /// Turns the caret's block, or each selected block, into a heading 1 (⌘⌥1).
        Heading1,
        /// … a heading 2 (⌘⌥2).
        Heading2,
        /// … a heading 3 (⌘⌥3).
        Heading3,
        /// … a to-do list item, or back (⌘⌥4).
        TodoList,
        /// … a bulleted list item, or back (⌘⌥5).
        BulletedList,
        /// … a numbered list item, or back (⌘⌥6).
        NumberedList,
        /// Wraps the caret's block, or the selected blocks, in a toggle (⌘⌥7).
        ToggleBlock,
        /// Turns the caret's block into a code block (⌘⌥8).
        CodeBlock,
    ]
);

pub(crate) fn init(cx: &mut App) {
    let ctx = Some(CONTEXT);
    // Keep native Cmd/Option vs Ctrl bindings static for both Kit versions.
    macro_rules! platform_key {
        ($mac_modifier:literal, $key:literal) => {
            if cfg!(target_os = "macos") {
                concat!($mac_modifier, "-", $key)
            } else {
                concat!("ctrl-", $key)
            }
        };
    }
    cx.bind_keys(vec![
        KeyBinding::new("backspace", Backspace, ctx),
        KeyBinding::new("delete", Delete, ctx),
        KeyBinding::new("enter", Enter, ctx),
        KeyBinding::new("left", MoveLeft, ctx),
        KeyBinding::new("right", MoveRight, ctx),
        KeyBinding::new("up", MoveUp, ctx),
        KeyBinding::new("down", MoveDown, ctx),
        KeyBinding::new("home", MoveHome, ctx),
        KeyBinding::new("end", MoveEnd, ctx),
        KeyBinding::new(platform_key!("alt", "left"), MoveWordLeft, ctx),
        KeyBinding::new(platform_key!("alt", "right"), MoveWordRight, ctx),
        KeyBinding::new(platform_key!("alt", "shift-left"), SelectWordLeft, ctx),
        KeyBinding::new(platform_key!("alt", "shift-right"), SelectWordRight, ctx),
        KeyBinding::new("shift-left", SelectLeft, ctx),
        KeyBinding::new("shift-right", SelectRight, ctx),
        KeyBinding::new("shift-up", SelectUp, ctx),
        KeyBinding::new("shift-down", SelectDown, ctx),
        KeyBinding::new("shift-home", SelectHome, ctx),
        KeyBinding::new("shift-end", SelectEnd, ctx),
        KeyBinding::new(platform_key!("cmd", "home"), MoveDocStart, ctx),
        KeyBinding::new(platform_key!("cmd", "end"), MoveDocEnd, ctx),
        KeyBinding::new(platform_key!("cmd", "shift-home"), SelectDocStart, ctx),
        KeyBinding::new(platform_key!("cmd", "shift-end"), SelectDocEnd, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-up", MoveDocStart, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-down", MoveDocEnd, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-shift-up", SelectDocStart, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-shift-down", SelectDocEnd, ctx),
        // D21: word deletes (Option on macOS, Ctrl elsewhere).
        KeyBinding::new(platform_key!("alt", "backspace"), DeleteWordLeft, ctx),
        KeyBinding::new(platform_key!("alt", "delete"), DeleteWordRight, ctx),
        // D21: macOS line keys and the emacs bindings of Cocoa text fields.
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-backspace", DeleteToLineStart, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-delete", DeleteToLineEnd, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("ctrl-k", DeleteToLineEnd, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("ctrl-a", MoveHome, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("ctrl-e", MoveEnd, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("ctrl-shift-a", SelectHome, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("ctrl-shift-e", SelectEnd, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("ctrl-d", Delete, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("ctrl-h", Backspace, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-left", MoveHome, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-right", MoveEnd, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-shift-left", SelectHome, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-shift-right", SelectEnd, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("alt-up", MoveParagraphStart, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("alt-down", MoveParagraphEnd, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("alt-shift-up", SelectParagraphStart, ctx),
        #[cfg(target_os = "macos")]
        KeyBinding::new("alt-shift-down", SelectParagraphEnd, ctx),
        // Elsewhere paragraph motion is Ctrl+Up/Down (Ctrl+Alt+arrows stay
        // the table keys, Ctrl+Home/End the document edges).
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-up", MoveParagraphStart, ctx),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-down", MoveParagraphEnd, ctx),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-shift-up", SelectParagraphStart, ctx),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-shift-down", SelectParagraphEnd, ctx),
        KeyBinding::new("tab", Indent, ctx),
        KeyBinding::new("shift-tab", Outdent, ctx),
        KeyBinding::new(platform_key!("cmd", "a"), SelectAll, ctx),
        KeyBinding::new(platform_key!("cmd", "z"), Undo, ctx),
        KeyBinding::new(platform_key!("cmd", "shift-z"), Redo, ctx),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-y", Redo, ctx),
        KeyBinding::new(platform_key!("cmd", "b"), ToggleBold, ctx),
        KeyBinding::new(platform_key!("cmd", "i"), ToggleItalic, ctx),
        KeyBinding::new(platform_key!("cmd", "e"), ToggleCode, ctx),
        KeyBinding::new(platform_key!("cmd", "u"), ToggleUnderline, ctx),
        KeyBinding::new(platform_key!("cmd", "shift-s"), ToggleStrikethrough, ctx),
        KeyBinding::new(platform_key!("cmd", "k"), EditLink, ctx),
        // "Normal text": the block (or each selected block) becomes a paragraph.
        KeyBinding::new(platform_key!("cmd", "alt-0"), NormalText, ctx),
        // Notion's turn-into keys, ⌘⌥1 to ⌘⌥8.
        KeyBinding::new(platform_key!("cmd", "alt-1"), Heading1, ctx),
        KeyBinding::new(platform_key!("cmd", "alt-2"), Heading2, ctx),
        KeyBinding::new(platform_key!("cmd", "alt-3"), Heading3, ctx),
        KeyBinding::new(platform_key!("cmd", "alt-4"), TodoList, ctx),
        KeyBinding::new(platform_key!("cmd", "alt-5"), BulletedList, ctx),
        KeyBinding::new(platform_key!("cmd", "alt-6"), NumberedList, ctx),
        KeyBinding::new(platform_key!("cmd", "alt-7"), ToggleBlock, ctx),
        KeyBinding::new(platform_key!("cmd", "alt-8"), CodeBlock, ctx),
        // Tables (D20): only act with the caret or a cell selection in a
        // table; elsewhere the keystroke propagates.
        KeyBinding::new(platform_key!("cmd", "alt-left"), TableInsertColumnLeft, ctx),
        KeyBinding::new(
            platform_key!("cmd", "alt-right"),
            TableInsertColumnRight,
            ctx,
        ),
        KeyBinding::new(platform_key!("cmd", "alt-up"), TableInsertRowAbove, ctx),
        KeyBinding::new(platform_key!("cmd", "alt-down"), TableInsertRowBelow, ctx),
        KeyBinding::new(platform_key!("cmd", "alt-backspace"), TableDeleteLine, ctx),
        KeyBinding::new("escape", SelectBlock, ctx),
        // Only with whole blocks selected: elsewhere Space types a space.
        KeyBinding::new(
            "space",
            PickUpBlocks,
            Some("BlockEditor && blocks_selected"),
        ),
        KeyBinding::new("escape", CloseTableMenu, Some("BlockEditor && table_menu")),
        KeyBinding::new("shift-enter", SoftBreak, ctx),
        KeyBinding::new(platform_key!("cmd", "enter"), ExitBlock, ctx),
        KeyBinding::new(platform_key!("cmd", "c"), Copy, ctx),
        KeyBinding::new(platform_key!("cmd", "x"), Cut, ctx),
        KeyBinding::new(platform_key!("cmd", "v"), Paste, ctx),
        KeyBinding::new(platform_key!("cmd", "d"), DuplicateBlocks, ctx),
        KeyBinding::new(platform_key!("cmd", "shift-v"), PastePlain, ctx),
        // Composer overrides only; standalone Newline/ModifiedEnter keep
        // Shift+Enter soft breaks and the platform secondary-Enter command.
        KeyBinding::new(
            "shift-enter",
            StructuralEnter,
            Some("BlockEditor && submit == enter"),
        ),
        KeyBinding::new(
            "ctrl-enter",
            SoftBreak,
            Some("BlockEditor && submit == enter"),
        ),
    ]);
}

/// Clipboard metadata that marks a copy as the editor's own inline Markdown
/// (D17). Paste parses tagged text as inline Markdown; untagged text keeps
/// the conservative import.
pub(crate) const COPY_TAG: &str = "gpui-kit/block-editor/inline-markdown/v1";

/// Clipboard metadata for a copy of several blocks, written as Markdown
/// (headings, lists, quotes, code, tables, tasks and marks). Paste parses it
/// back into blocks.
pub(crate) const BLOCKS_COPY_TAG: &str = "gpui-kit/block-editor/blocks-markdown/v1";

/// What the clipboard item says about where it came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyKind {
    /// Text from elsewhere: the conservative import.
    External,
    /// The editor's own copy inside one block: inline Markdown (D17).
    Inline,
    /// The editor's own copy of whole or partial blocks: block Markdown.
    Blocks,
}

impl CopyKind {
    fn of(item: &ClipboardItem) -> Self {
        match item.metadata() {
            Some(m) if m == COPY_TAG => Self::Inline,
            Some(m) if m == BLOCKS_COPY_TAG => Self::Blocks,
            _ => Self::External,
        }
    }

    fn tag(self) -> Option<&'static str> {
        match self {
            Self::External => None,
            Self::Inline => Some(COPY_TAG),
            Self::Blocks => Some(BLOCKS_COPY_TAG),
        }
    }
}

/// Events emitted by [`BlockEditorState`].
#[non_exhaustive]
#[derive(Clone, Debug)]
pub enum BlockEditorEvent {
    /// Once per committed transaction, including undo and redo.
    Changed {
        revision: u64,
        origin: EditOrigin,
    },
    SelectionChanged,
    /// Cmd/Ctrl+K: the host should show its link popover (D14) for the
    /// selection or the link at the caret, then call
    /// [`BlockEditorState::set_link`]. `url` is the current link, if any.
    EditLinkRequested {
        url: Option<SharedString>,
    },
    /// Cmd/Ctrl+click on a link. The editor never opens a browser.
    LinkClicked {
        url: SharedString,
    },
    /// The link under the mouse changed (`None` when it left a link).
    LinkHovered {
        url: Option<SharedString>,
    },
    Focus,
    Blur,
    /// Enter requested submission; emitted only outside IME composition. The
    /// owner applies completion/picker and domain-send policy, in that order.
    SubmitRequested,
    /// Semantic paste interception, shared by keyboard and native actions.
    /// The owner must resolve this request with `apply_paste`; stale requests
    /// are rejected instead of pasting into a later selection/document.
    PasteRequested {
        request: PasteRequest,
        item: ClipboardItem,
    },
}

/// Which Enter action requests submission. Newline is the document-editor default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SubmitPolicy {
    #[default]
    Newline,
    /// Enter submits; Shift+Enter edits structurally and Ctrl+Enter inserts
    /// a cell soft break. On macOS Cmd+Enter also submits.
    Enter,
    ModifiedEnter,
}

/// Whether paste uses editor defaults or is first offered to the host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipboardPolicy {
    #[default]
    Editor,
    Host,
}

type InputRuleFilter = Arc<dyn Fn(super::InputRule, &str) -> bool + Send + Sync>;

/// An intercepted semantic paste tied to the editor's current document and
/// selection. Resolve once; no synthetic key events or OS clipboard access is
/// needed when delivering an explicit `ClipboardItem`.
#[derive(Clone, Debug)]
pub struct PasteRequest {
    range: super::CapturedRange,
    plain: bool,
    /// Where the item came from (the editor's own tagged copies, D17).
    copy: CopyKind,
    sequence: u64,
}

/// D22: a press on a top-level block's handle. It becomes a reorder drag
/// once the pointer moves past a small threshold; until then the press is
/// an ordinary click.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BlockDrag {
    /// The dragged block, or the first of a run of selected blocks.
    pub(crate) block: BlockId,
    /// How many top-level blocks are dragged, from `block` on: 1 for one
    /// block, more for a run of selected blocks dragged together.
    pub(crate) count: usize,
    pub(crate) start: Point<Pixels>,
    pub(crate) active: bool,
    /// The gap between top-level blocks the block would drop into.
    pub(crate) drop: Option<usize>,
    /// The pointer now, and when it got there.
    pub(crate) at: Point<Pixels>,
    pub(crate) moved: crate::clock::Instant,
    /// The pointer's vertical speed, in points a second, smoothed over the last few moves.
    pub(crate) velocity: f32,
    /// The top of the editor's content in window y at the press. Scrolling
    /// moves it, so the drag measures in content y, which scrolling leaves
    /// alone.
    pub(crate) start_top: Pixels,
    /// The document revision at the press. An edit that lands mid-drag
    /// makes the measured blocks stale, and cancels the drag.
    pub(crate) revision: u64,
    /// Lifted by a finger: a long press, then a move (see [`BlockEditorState::touch_moved`]).
    pub(crate) by_touch: bool,
    /// Whether the blocks are dragged out of a column, not from the top level: they don't
    /// slide the others aside, and drop where `side` says.
    pub(crate) nested: bool,
    /// Where they drop when it isn't a gap between top-level blocks (see `side_drop.rs`).
    pub(crate) side: Option<super::side_drop::Target>,
    /// Picked up by the keyboard: its drop and side are set by its steps (see `dnd`), not
    /// worked out from where its pointer is.
    pub(crate) by_keys: bool,
}

impl BlockDrag {
    pub(crate) fn new(
        (block, count): (BlockId, usize),
        at: Point<Pixels>,
        top: Pixels,
        revision: u64,
    ) -> Self {
        Self {
            block,
            count,
            start: at,
            active: false,
            drop: None,
            at,
            moved: crate::clock::Instant::now(),
            velocity: 0.,
            start_top: top,
            revision,
            by_touch: false,
            nested: false,
            side: None,
            by_keys: false,
        }
    }

    /// The blocks' motion as gpui-dnd's `SortableState` takes it, in content y, where `top`
    /// is the content's top in window y now.
    pub(crate) fn dragged(&self, top: Pixels) -> gpui_dnd::sortable_state::Dragged<BlockId> {
        let pointer = self.at.y - top;
        gpui_dnd::sortable_state::Dragged {
            first: self.block,
            count: self.count,
            dy: f32::from(pointer - (self.start.y - self.start_top)),
            pointer: f32::from(pointer),
            velocity: self.velocity,
        }
    }
}

/// IME composition in progress: the marked byte range in one leaf.
#[derive(Clone, Debug)]
struct Marked {
    block: BlockId,
    range: Range<usize>,
}

pub struct BlockEditorState {
    pub(crate) model: BlockEditorModel,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) blink_cursor: Entity<BlinkCursor>,
    pub(crate) style: BlockEditorStyle,
    pub(crate) snapshots: SnapshotCache,
    /// Last complete frame, written by the element after prepaint.
    pub(crate) frame: Rc<RefCell<FrameLayout>>,
    pub(crate) cull: Rc<RefCell<super::cull::CullState>>,
    /// The accessible value (document text), cached per revision (D8).
    pub(crate) a11y_value: RefCell<Option<(u64, SharedString)>>,
    /// What assistive technology calls the editor (see `set_accessibility_label`).
    pub(crate) a11y_label: SharedString,
    /// Scroll container to keep the caret in view (see `set_scroll_handle`).
    pub(crate) scroll_handle: Option<gpui::ScrollHandle>,
    /// The caret moved and should be scrolled into view after layout.
    pub(crate) reveal: std::cell::Cell<bool>,
    /// Each drawn table's sideways scroll, by the table's key: a table whose columns' minimum
    /// widths add up to more than the page's text column scrolls inside its own box.
    pub(crate) table_scrolls: super::draw::TableScrolls,
    /// Finding on the page: the query, its matches, and the one shown (see [`Self::find`]).
    find: Option<Find>,
    /// Text the host tints (see [`Self::set_tints`]).
    tints: Vec<(BlockId, std::ops::Range<usize>)>,
    marked: Option<Marked>,
    /// An IME composition opened an undo group that is not committed yet.
    composition_open: bool,
    /// Remembered x for repeated up/down.
    goal_x: Option<Pixels>,
    pub(crate) dragging: bool,
    /// A press in the page's margin, beside the blocks: dragging from it selects the blocks it
    /// sweeps over, whole, as Notion's does.
    sweep: Option<Point<Pixels>>,
    /// A press on a block handle, and the drag to reorder it (D22).
    pub(crate) block_drag: Option<BlockDrag>,
    /// Whether the long press in progress began off the text, so moving lifts its block.
    touch_lifts: bool,
    /// The editor's content as its block drags' target, registered each frame (see `dnd`).
    pub(crate) dnd_target: RefCell<Option<gpui_dnd::TargetHold>>,
    /// A keyboard drag's places (see `dnd`).
    pub(crate) key_drop: Option<super::dnd::KeyDrop>,
    /// The motion of top-level blocks changing places: gpui-dnd's `SortableState`, which this
    /// editor drives from its prepaint.
    pub(crate) reorder: gpui_dnd::SortableState<BlockId>,
    readonly: bool,
    image_policy: super::ImagePolicy,
    image_source: Option<ImageSourceFn>,
    code_highlighter: Option<CodeHighlightFn>,
    pub(crate) highlights: HighlightCache,
    submit_policy: SubmitPolicy,
    clipboard_policy: ClipboardPolicy,
    paste_sequence: u64,
    pending_paste: Option<u64>,
    input_rules: Vec<super::input_rule::InputRule>,
    input_rule_filter: Option<InputRuleFilter>,
    hovered_link: Option<SharedString>,
    /// The mouse is over a task checkbox, or a link with Cmd/Ctrl held.
    pub(crate) pointer_hand: bool,
    /// The open table grip menu (D20).
    pub(crate) table_menu: Option<super::table_ui::TableMenu>,
    /// The table grips the pointer shows (to repaint on change).
    pub(crate) table_hover: Vec<(BlockId, crate::TableLine)>,
    /// The pointer is on a table grip (grab cursor).
    pub(crate) grip_hover: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<BlockEditorEvent> for BlockEditorState {}

impl Focusable for BlockEditorState {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BlockEditorState {
    /// Create an editor holding one empty paragraph.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let blink_cursor = cx.new(|_| BlinkCursor::new());
        // Focus and blink wiring as in `InputBaseState::new_in_mode` (§7.1).
        let subscriptions = vec![
            cx.observe(&blink_cursor, |_, _, cx| cx.notify()),
            cx.on_focus(&focus_handle, window, |this, _, cx| {
                this.blink_cursor.update(cx, |b, cx| b.start(cx));
                cx.emit(BlockEditorEvent::Focus);
            }),
            cx.on_blur(&focus_handle, window, |this, _, cx| {
                this.blink_cursor.update(cx, |b, cx| b.stop(cx));
                this.model.break_coalescing();
                this.end_composition();
                cx.emit(BlockEditorEvent::Blur);
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() && this.focus_handle.is_focused(window) {
                    this.blink_cursor.update(cx, |b, cx| b.start(cx));
                }
            }),
        ];
        let model = BlockEditorModel::from_markdown("", super::Extensions::bare())
            .unwrap_or_else(|_| unreachable!("empty source always parses"));
        Self {
            model,
            focus_handle,
            blink_cursor,
            style: BlockEditorStyle::default(),
            snapshots: SnapshotCache::default(),
            frame: Rc::default(),
            cull: Rc::default(),
            a11y_value: RefCell::default(),
            a11y_label: "Editor".into(),
            scroll_handle: Some(gpui::ScrollHandle::new()),
            reveal: Default::default(),
            table_scrolls: Rc::default(),
            find: None,
            tints: Vec::new(),
            marked: None,
            composition_open: false,
            goal_x: None,
            dragging: false,
            block_drag: None,
            sweep: None,
            touch_lifts: false,
            dnd_target: RefCell::new(None),
            key_drop: None,
            reorder: Default::default(),
            readonly: false,
            image_policy: super::ImagePolicy::default(),
            image_source: None,
            code_highlighter: None,
            highlights: Rc::default(),
            submit_policy: SubmitPolicy::default(),
            clipboard_policy: ClipboardPolicy::default(),
            paste_sequence: 0,
            pending_paste: None,
            input_rules: super::input_rule::InputRule::markdown_defaults(),
            input_rule_filter: None,
            hovered_link: None,
            pointer_hand: false,
            table_menu: None,
            table_hover: Vec::new(),
            grip_hover: false,
            _subscriptions: subscriptions,
        }
    }

    pub fn with_submit_policy(mut self, policy: SubmitPolicy) -> Self {
        self.submit_policy = policy;
        self
    }
    /// Replace the policy; notify the editor after changing it so the
    /// retained view's policy-scoped key context is refreshed.
    pub fn set_submit_policy(&mut self, policy: SubmitPolicy) {
        self.submit_policy = policy;
    }
    pub(crate) fn key_context(&self) -> gpui::KeyContext {
        let mut context = gpui::KeyContext::default();
        context.add(CONTEXT);
        if self.submit_policy == SubmitPolicy::Enter {
            context.set("submit", "enter");
        }
        if self.table_menu.is_some() {
            context.add("table_menu");
        }
        // Whole blocks selected: Space picks them up.
        if !self.readonly && self.model.selected_blocks().is_some() {
            context.add("blocks_selected");
        }
        context
    }
    pub fn with_clipboard_policy(mut self, policy: ClipboardPolicy) -> Self {
        self.clipboard_policy = policy;
        self
    }
    pub fn set_clipboard_policy(&mut self, policy: ClipboardPolicy) {
        self.clipboard_policy = policy;
    }
    /// The retained scroll owner; content-sized wrappers share this handle.
    pub fn scroll_handle(&self) -> Option<gpui::ScrollHandle> {
        self.scroll_handle.clone()
    }

    /// Builder: the Markdown input rules to run while typing (D13). The
    /// default is [`InputRule::markdown_defaults`](super::InputRule); pass an
    /// empty list to type Markdown literally.
    pub fn with_input_rules(
        mut self,
        rules: impl IntoIterator<Item = super::input_rule::InputRule>,
    ) -> Self {
        self.input_rules = rules.into_iter().collect();
        self
    }

    /// Pure policy invoked before an enabled input rule rewrites typed content.
    /// Return false when a host workflow (e.g. completion) owns the same sigil.
    /// Receives leaf-native text before the caret, never serialized offsets;
    /// must not perform I/O or re-enter the editor. Defaults to allowing rules.
    pub fn with_input_rule_filter(
        mut self,
        filter: impl Fn(super::InputRule, &str) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.input_rule_filter = Some(Arc::new(filter));
        self
    }

    /// Replace the input rules (see [`Self::with_input_rules`]).
    pub fn set_input_rules(
        &mut self,
        rules: impl IntoIterator<Item = super::input_rule::InputRule>,
    ) {
        self.input_rules = rules.into_iter().collect();
    }

    /// Check or uncheck the task item holding `block` (a list item or its
    /// text leaf); one undo step (D14). The selection is kept.
    pub fn set_task_checked(&mut self, block: BlockId, checked: bool, cx: &mut Context<Self>) {
        if self.readonly {
            return;
        }
        let leaf = if self.model.doc.inline(block).is_some() {
            block
        } else {
            match self.model.doc.children(block).first() {
                Some(child) => *child,
                None => return,
            }
        };
        self.model.break_coalescing();
        self.edit(
            EditOrigin::Command("set_task_checked"),
            |m| m.set_item_checked(leaf, checked).map(|_| ()),
            cx,
        );
        self.model.break_coalescing();
    }

    fn rule_on(&self, kind: super::input_rule::RuleKind) -> bool {
        self.input_rules.iter().any(|rule| rule.0 == kind)
            && self.input_rule_filter.as_ref().is_none_or(|filter| {
                filter(
                    super::InputRule(kind),
                    self.model.caret_prefix().unwrap_or_default(),
                )
            })
    }

    /// Builder: the Markdown extensions the editor parses and draws with:
    /// custom nodes, and the block surfaces callouts and toggles are drawn
    /// in (see [`crate::surfaces`]). Set before `with_source`; the document
    /// so far is parsed again with them.
    pub fn with_markdown_extensions(mut self, extensions: super::Extensions) -> Self {
        let source = self.model.source();
        if let Ok(model) = BlockEditorModel::from_markdown(&source, extensions) {
            self.model = model;
            self.snapshots.invalidate();
        }
        self
    }

    /// Builder: initial Markdown.
    pub fn with_source(mut self, source: &str) -> Self {
        let _ = self.model.set_source(source);
        self.snapshots.invalidate();
        self
    }

    /// Replace the content. No `Changed` event; clears history.
    pub fn set_source(&mut self, source: &str, cx: &mut Context<Self>) -> Result<(), SharedString> {
        self.model.set_source(source)?;
        self.marked = None;
        self.composition_open = false;
        self.pending_paste = None;
        self.snapshots.invalidate();
        cx.notify();
        Ok(())
    }

    /// The document as canonical Markdown.
    pub fn source(&self) -> String {
        self.model.source()
    }

    /// Shared canonical source, materialized at most once per revision.
    pub fn source_snapshot(&self) -> super::SourceSnapshot {
        self.model.source_snapshot()
    }

    pub fn capture_caret(&self) -> Result<super::CapturedRange, super::CapturedRangeError> {
        self.model.capture_caret()
    }
    pub fn capture_selection(&self) -> Result<super::CapturedRange, super::CapturedRangeError> {
        self.model.capture_selection()
    }
    pub fn capture_suffix(
        &self,
        len: usize,
    ) -> Result<super::CapturedRange, super::CapturedRangeError> {
        self.model.capture_suffix(len)
    }
    pub fn capture_leaf_range(
        &self,
        range: std::ops::Range<usize>,
    ) -> Result<super::CapturedRange, super::CapturedRangeError> {
        self.model.capture_leaf_range(range)
    }
    /// Configure presentation/resource admission without mutating the document.
    pub fn with_image_policy(mut self, policy: super::ImagePolicy) -> Self {
        self.image_policy = policy;
        self
    }
    pub fn set_image_policy(&mut self, policy: super::ImagePolicy, cx: &mut Context<Self>) {
        self.image_policy = policy;
        self.snapshots.invalidate();
        cx.notify();
    }
    pub fn image_policy(&self) -> super::ImagePolicy {
        self.image_policy
    }
    /// Builder: how pictures' addresses become images, for a host that loads them itself (from
    /// its own cache or storage, with its own rules about the network). Without one, GPUI's
    /// loader is handed the address.
    pub fn with_image_source(mut self, source: ImageSourceFn) -> Self {
        self.image_source = Some(source);
        self
    }
    /// Sets or clears the host's image loader (see [`Self::with_image_source`]), and draws the
    /// pictures again.
    pub fn set_image_source(&mut self, source: Option<ImageSourceFn>, cx: &mut Context<Self>) {
        self.image_source = source;
        self.snapshots.invalidate();
        cx.notify();
    }
    /// The loader pictures are drawn through: none under [`super::ImagePolicy::Placeholder`],
    /// which shows their descriptions instead.
    pub(crate) fn image_source(&self) -> Option<ImageSourceFn> {
        match self.image_policy {
            super::ImagePolicy::Placeholder => None,
            _ => self.image_source.clone(),
        }
    }

    /// Highlights code blocks with the host's highlighter (see [`CodeHighlightFn`]).
    pub fn with_code_highlighter(mut self, highlighter: CodeHighlightFn) -> Self {
        self.code_highlighter = Some(highlighter);
        self
    }
    /// Sets or clears the host's highlighter (see [`Self::with_code_highlighter`]), and draws
    /// the code blocks again.
    pub fn set_code_highlighter(
        &mut self,
        highlighter: Option<CodeHighlightFn>,
        cx: &mut Context<Self>,
    ) {
        self.code_highlighter = highlighter;
        self.highlights.borrow_mut().clear();
        self.snapshots.invalidate();
        cx.notify();
    }
    pub(crate) fn code_highlighter(&self) -> Option<CodeHighlightFn> {
        self.code_highlighter.clone()
    }

    pub fn caret_prefix_snapshot(&self) -> Option<SharedString> {
        self.model.caret_prefix_snapshot()
    }
    pub fn caret_prefix(&self) -> Option<&str> {
        self.model.caret_prefix()
    }
    pub fn is_capture_current(&self, range: &super::CapturedRange) -> bool {
        self.model.is_capture_current(range)
    }
    pub fn replace_captured(
        &mut self,
        range: &mut super::CapturedRange,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), super::CapturedRangeError> {
        if self.readonly || self.marked.is_some() {
            return Err(super::CapturedRangeError::Stale);
        }
        self.model.replace_captured(range, text)?;
        self.after_edit(EditOrigin::Api, cx);
        Ok(())
    }
    pub fn select_end(&mut self, cx: &mut Context<Self>) -> Result<(), super::SelectionError> {
        self.model.select_end()?;
        self.selection_changed(cx);
        Ok(())
    }
    /// What assistive technology calls the editor's text, "Editor" unless set: the document's
    /// name or its kind ("Page", "Notes").
    pub fn set_accessibility_label(
        &mut self,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.a11y_label = label.into();
        cx.notify();
    }

    /// Leaves the view where it is after the last edit, which would otherwise scroll the caret
    /// into view: for an edit the app makes away from the caret, such as a bookmark's page
    /// filled in while the reader has scrolled elsewhere.
    pub fn keep_view(&mut self) {
        self.reveal.set(false);
    }

    /// Reveal the current caret after viewport/layout changes without moving it.
    pub fn reveal_caret(&mut self, cx: &mut Context<Self>) {
        self.reveal.set(true);
        cx.notify();
    }
    /// Fence host callbacks on external owner changes without reparsing content.
    pub fn invalidate_captures(&mut self) {
        self.model.invalidate_captures();
        self.pending_paste = None;
    }
    pub fn is_composing(&self) -> bool {
        self.marked.is_some()
    }

    /// The headless model (document, selection, history).
    pub fn model(&self) -> &BlockEditorModel {
        &self.model
    }

    /// Document revision; bumped by every committed transaction.
    pub fn revision(&self) -> u64 {
        self.model.revision()
    }

    /// The current selection.
    pub fn selection(&self) -> &BlockSelection {
        self.model.selection()
    }

    /// Kind of the text block holding the caret, if any.
    pub fn block_kind_at_caret(&self) -> Option<BlockKind> {
        self.model.block_kind_at_caret()
    }

    /// Override caret, selection and composition colours (`BlockEditorStyle`).
    pub fn set_editor_style(&mut self, style: BlockEditorStyle, cx: &mut Context<Self>) {
        self.style = style;
        cx.notify();
    }

    /// The editor style overrides in effect.
    pub fn editor_style(&self) -> &BlockEditorStyle {
        &self.style
    }

    /// The scroll container the editor sits in (its `track_scroll` handle).
    /// With one set, the caret is scrolled into view after it moves; blocks
    /// outside the container's visible area are culled either way.
    pub fn set_scroll_handle(&mut self, handle: gpui::ScrollHandle) {
        self.scroll_handle = Some(handle);
    }

    /// Whether edits are blocked (navigation and selection still work).
    pub fn is_readonly(&self) -> bool {
        self.readonly
    }

    /// Block or allow edits.
    pub fn set_readonly(&mut self, readonly: bool, cx: &mut Context<Self>) {
        self.readonly = readonly;
        cx.notify();
    }

    /// Focus the editor.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle, cx);
    }

    /// Set the selection; emits `SelectionChanged`.
    pub fn set_selection(
        &mut self,
        selection: BlockSelection,
        cx: &mut Context<Self>,
    ) -> Result<(), super::SelectionError> {
        self.model.set_selection(selection)?;
        self.selection_changed(cx);
        Ok(())
    }

    /// Run a model command as one transaction.
    pub fn run(
        &mut self,
        command: EditorCommand,
        cx: &mut Context<Self>,
    ) -> Result<bool, CommandError> {
        // Opening or closing a toggle is how a reader sees its body, so it
        // works read-only too, as view state: no undo step, no `Changed`.
        if self.readonly
            && let EditorCommand::SetToggleOpen { block, open } = command
        {
            let selection = self.model.selection().clone();
            let changed = self.model.set_toggle_open_as_view(block, open)?;
            if self.model.selection() != &selection {
                cx.emit(BlockEditorEvent::SelectionChanged);
            }
            cx.notify();
            return Ok(changed);
        }
        if self.readonly {
            return Ok(false);
        }
        let name = command_name(&command);
        self.end_composition();
        let revision = self.model.revision();
        let selection = self.model.selection().clone();
        let changed = self.model.run(command)?;
        if self.model.revision() != revision {
            self.after_edit(EditOrigin::Command(name), cx);
        } else if self.model.selection() != &selection {
            // Moved only (Tab to the next table cell): the caret is shown where it went.
            self.selection_changed(cx);
        } else {
            // Stored-mark toggles change no text but show in the toolbar.
            cx.notify();
        }
        Ok(changed)
    }

    /// Finds `query` on the page: every match is highlighted, and the first at or after the
    /// selection's start is selected and scrolled to. Letters match whatever their case unless `case_sensitive`.
    /// The matches follow edits until [`Self::clear_find`].
    pub fn find(&mut self, query: &str, case_sensitive: bool, cx: &mut Context<Self>) {
        self.find_words(query, case_sensitive, false, cx);
    }

    /// As [`Self::find`], and with `whole_word` only matches that aren't part of a longer word.
    pub fn find_words(
        &mut self,
        query: &str,
        case_sensitive: bool,
        whole_word: bool,
        cx: &mut Context<Self>,
    ) {
        let matches = self.model.find_words(query, case_sensitive, whole_word);
        // From where the selection starts, so a selected word is its own first match.
        let current = self
            .model
            .doc
            .resolve_selection(self.model.selection())
            .ok()
            .and_then(|range| {
                self.first_match_from(&matches, range.start.block, range.start.offset)
            })
            .or((!matches.is_empty()).then_some(0));
        self.find = Some(Find {
            query: query.to_string(),
            case_sensitive,
            whole_word,
            matches,
            current,
        });
        self.show_match(cx);
    }

    /// Selects the next match, after the last back to the first.
    pub fn find_next(&mut self, cx: &mut Context<Self>) {
        self.step_match(true, cx);
    }

    /// Selects the previous match, before the first back to the last.
    pub fn find_previous(&mut self, cx: &mut Context<Self>) {
        self.step_match(false, cx);
    }

    /// Stops finding: nothing is highlighted any more. The selection stays.
    pub fn clear_find(&mut self, cx: &mut Context<Self>) {
        if self.find.take().is_some() {
            cx.notify();
        }
    }

    /// Tints text, as a comment marks the words it's about: byte ranges of text leaves, drawn
    /// under the find matches and the selection. Replaces the ranges set before; an empty list
    /// clears them. They don't follow edits: set them again when the document changes. A range
    /// past its leaf's end is cut at the end, and one of a block the document no longer has is
    /// left out.
    pub fn set_tints(
        &mut self,
        ranges: Vec<(BlockId, std::ops::Range<usize>)>,
        cx: &mut Context<Self>,
    ) {
        if ranges != self.tints {
            self.tints = ranges;
            cx.notify();
        }
    }

    /// The tinted text (see [`Self::set_tints`]).
    pub fn tints(&self) -> &[(BlockId, std::ops::Range<usize>)] {
        &self.tints
    }

    /// The matches being shown, in document order, and which is selected.
    pub fn find_matches(&self) -> (&[super::FindMatch], Option<usize>) {
        match &self.find {
            Some(find) => (&find.matches, find.current),
            None => (&[], None),
        }
    }

    /// Replaces the selected match with `text`, keeping the marks it had, and selects the next.
    /// `false` when there's no match or the editor is read-only.
    pub fn replace_match(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let Some(m) = self.current_match() else {
            return false;
        };
        if self.readonly {
            return false;
        }
        if self.select_to_replace(&m).is_err()
            || self
                .model
                .insert_text(text, EditOrigin::Command("replace"))
                .is_err()
        {
            return false;
        }
        self.after_edit(EditOrigin::Command("replace"), cx);
        if let Some(find) = &mut self.find {
            find.current = Self::match_from(
                &self.model,
                &find.matches,
                m.block,
                m.range.start + text.len(),
            )
            .or((!find.matches.is_empty()).then_some(0));
        }
        self.show_match(cx);
        true
    }

    /// Replaces every match with `text`, as one undo step, and returns how many.
    pub fn replace_all_matches(&mut self, text: &str, cx: &mut Context<Self>) -> usize {
        let matches = match &self.find {
            Some(find) if !self.readonly => find.matches.clone(),
            _ => return 0,
        };
        let replaced = self.group_edits(cx, |state, _| {
            // Last first, so the ranges before each stay where they were.
            let mut replaced = 0;
            for m in matches.iter().rev() {
                if state.select_to_replace(m).is_ok()
                    && state
                        .model
                        .insert_text(text, EditOrigin::Command("replace_all"))
                        .is_ok()
                {
                    replaced += 1;
                }
            }
            replaced
        });
        if replaced > 0 {
            self.after_edit(EditOrigin::Command("replace_all"), cx);
        }
        replaced
    }

    fn current_match(&self) -> Option<super::FindMatch> {
        let find = self.find.as_ref()?;
        find.matches.get(find.current?).cloned()
    }

    fn select_match(&mut self, m: &super::FindMatch) -> Result<(), super::SelectionError> {
        self.model.set_selection(BlockSelection::Text {
            anchor: BlockPosition::new(m.block, m.range.start),
            head: BlockPosition::new(m.block, m.range.end),
        })
    }

    /// Selects `m` so typing replaces it with text marked as its first character is.
    fn select_to_replace(&mut self, m: &super::FindMatch) -> Result<(), super::SelectionError> {
        self.select_match(m)?;
        self.model.stored_marks = self
            .model
            .doc
            .inline(m.block)
            .and_then(|inline| inline.mark_after(m.range.start))
            .cloned();
        Ok(())
    }

    /// Selects the current match and scrolls to it.
    fn show_match(&mut self, cx: &mut Context<Self>) {
        if let Some(m) = self.current_match()
            && self.select_match(&m).is_ok()
        {
            self.reveal.set(true);
            self.selection_changed(cx);
        }
        cx.notify();
    }

    fn step_match(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else {
            return;
        };
        let n = find.matches.len();
        if n == 0 {
            return;
        }
        find.current = Some(match find.current {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None => 0,
        });
        self.show_match(cx);
    }

    /// Finds the query again after an edit, keeping the place among the matches.
    fn refind(&mut self) {
        let Some(find) = &self.find else {
            return;
        };
        let matches = self
            .model
            .find_words(&find.query, find.case_sensitive, find.whole_word);
        let current = find
            .current
            .map(|i| i.min(matches.len().saturating_sub(1)))
            .filter(|_| !matches.is_empty());
        if let Some(find) = &mut self.find {
            find.matches = matches;
            find.current = current;
        }
    }

    fn first_match_from(
        &self,
        matches: &[super::FindMatch],
        block: BlockId,
        offset: usize,
    ) -> Option<usize> {
        Self::match_from(&self.model, matches, block, offset)
    }

    /// The first of `matches` at or after `offset` in `block`, in document order.
    fn match_from(
        model: &BlockEditorModel,
        matches: &[super::FindMatch],
        block: BlockId,
        offset: usize,
    ) -> Option<usize> {
        let order: std::collections::HashMap<BlockId, usize> = model
            .document()
            .leaves()
            .enumerate()
            .map(|(i, leaf)| (leaf.id(), i))
            .collect();
        let at = (order.get(&block).copied()?, offset);
        matches
            .iter()
            .position(|m| (order.get(&m.block).copied().unwrap_or(0), m.range.start) >= at)
    }

    /// Run `f`, and keep every edit it makes as one undo step: a host's change made of several
    /// calls (taking back a typed `/…`, then running a command) undoes in one go. Each edit
    /// still sends its own `Changed`.
    pub fn group_edits<R>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Context<Self>) -> R,
    ) -> R {
        self.model.history.begin_transaction();
        let out = f(self, cx);
        self.model.history.commit_transaction();
        out
    }

    /// Undo the last transaction (or IME composition) group.
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        if self.readonly {
            return;
        }
        if self.model.undo() {
            self.after_edit(EditOrigin::Undo, cx);
        }
    }

    /// Redo the last undone group.
    pub fn redo(&mut self, cx: &mut Context<Self>) {
        if self.readonly {
            return;
        }
        if self.model.redo() {
            self.after_edit(EditOrigin::Redo, cx);
        }
    }

    /// The document as plain text for assistive technology (D8): leaves in
    /// order, one per line, inline atoms dropped. Built at most once per
    /// revision, and only asked for while accessibility is active.
    pub(crate) fn accessible_value(&self) -> SharedString {
        let revision = self.model.revision();
        if let Some((cached, value)) = &*self.a11y_value.borrow()
            && *cached == revision
        {
            return value.clone();
        }
        let doc = &self.model.doc;
        let value: SharedString = doc
            .leaves()
            .iter()
            .filter_map(|id| doc.leaf_text(*id))
            .map(|text| text.replace(super::inline::ATOM_CHAR, ""))
            .collect::<Vec<_>>()
            .join("\n")
            .into();
        *self.a11y_value.borrow_mut() = Some((revision, value.clone()));
        value
    }

    pub(crate) fn snapshot(&mut self) -> Rc<Snapshot> {
        self.snapshots.snapshot(&self.model.doc)
    }

    /// Blocks that are always laid out: the selection ends, the IME
    /// composition, and their ancestors.
    pub(crate) fn pinned_blocks(&self) -> Vec<BlockId> {
        let doc = &self.model.doc;
        let mut ids = match self.model.selection() {
            BlockSelection::Text { anchor, head } => vec![anchor.block, head.block],
            BlockSelection::Blocks { anchor, head } | BlockSelection::Cells { anchor, head } => {
                vec![*anchor, *head]
            }
        };
        if let Some((block, _)) = self.marked_range() {
            ids.push(block);
        }
        // Every ancestor, so a chunk of a long list holding the caret's item
        // is pinned too.
        ids.into_iter().flat_map(|id| doc.path(id)).collect()
    }

    /// Per-leaf selected byte ranges, for painting.
    pub(crate) fn selection_ranges(&self) -> Vec<(BlockId, Range<usize>)> {
        if let Some(cells) = self.model.selected_cells() {
            return cells
                .into_iter()
                .flatten()
                .map(|c| (c, 0..self.model.doc.leaf_len(c).unwrap_or(0)))
                .collect();
        }
        let Ok(range) = self.model.doc.resolve_selection(self.model.selection()) else {
            return Vec::new();
        };
        if range.is_collapsed() {
            return Vec::new();
        }
        self.model
            .text_ranges(range)
            .into_iter()
            .map(|(id, lo, hi)| (id, lo..hi))
            .collect()
    }

    pub(crate) fn marked_range(&self) -> Option<(BlockId, Range<usize>)> {
        self.marked.as_ref().map(|m| (m.block, m.range.clone()))
    }

    pub(crate) fn show_caret(&self, window: &Window, cx: &App) -> bool {
        self.focus_handle.is_focused(window) && self.blink_cursor.read(cx).visible()
    }

    // ---- internal edit plumbing -------------------------------------------

    fn after_edit(&mut self, origin: EditOrigin, cx: &mut Context<Self>) {
        self.refind();
        self.goal_x = None;
        self.reveal.set(true);
        self.pause_blink(cx);
        cx.emit(BlockEditorEvent::Changed {
            revision: self.model.revision(),
            origin,
        });
        cx.emit(BlockEditorEvent::SelectionChanged);
        cx.notify();
    }

    fn selection_changed(&mut self, cx: &mut Context<Self>) {
        self.reveal.set(true);
        self.pause_blink(cx);
        cx.emit(BlockEditorEvent::SelectionChanged);
        cx.notify();
    }

    fn pause_blink(&mut self, cx: &mut Context<Self>) {
        self.blink_cursor.update(cx, |b, cx| b.pause(cx));
    }

    fn edit(
        &mut self,
        origin: EditOrigin,
        f: impl FnOnce(&mut BlockEditorModel) -> Result<(), CommandError>,
        cx: &mut Context<Self>,
    ) {
        if self.readonly {
            return;
        }
        let revision = self.model.revision();
        // Errors (e.g. typing into a code block, Phase 4) leave the document
        // untouched; the spike ignores them.
        let _ = f(&mut self.model);
        if self.model.revision() != revision {
            self.after_edit(origin, cx);
        } else {
            cx.notify();
        }
    }

    fn end_composition(&mut self) {
        self.marked = None;
        if std::mem::take(&mut self.composition_open) {
            self.model.history.commit_transaction();
        }
    }

    /// Whether an IME undo group is open (tests: it must never leak).
    #[cfg(test)]
    pub(crate) fn composition_open(&self) -> bool {
        self.composition_open
    }

    /// A whole-block selection collapses to its start or end.
    /// With blocks selected, ↑ or ↓: the block before or after the selection's head is
    /// selected instead, or added to it (`extend`). Returns whether the key was the selection's.
    fn step_blocks(&mut self, down: bool, extend: bool, cx: &mut Context<Self>) -> bool {
        let BlockSelection::Blocks { anchor, head } = *self.model.selection() else {
            return false;
        };
        let doc = &self.model.doc;
        let Some((parent, ix)) = doc.index_in_parent(head) else {
            return false;
        };
        let siblings = doc.children(parent);
        let next = if down {
            siblings.get(ix + 1)
        } else {
            ix.checked_sub(1).and_then(|i| siblings.get(i))
        };
        // At the first or last block the head stays (and a plain arrow leaves only it selected).
        let next = next.copied().unwrap_or(head);
        let anchor = if extend { anchor } else { next };
        let _ = self
            .model
            .set_selection(BlockSelection::Blocks { anchor, head: next });
        self.selection_changed(cx);
        true
    }

    /// The block Esc selects for `leaf`: the nearest block holding it that sits in the page, a
    /// list or a column, so a list item is selected as an item and a line in a quote as the
    /// whole quote.
    fn selectable_block(&self, leaf: BlockId) -> Option<BlockId> {
        use super::kind::BlockKindData;
        let doc = &self.model.doc;
        let mut block = leaf;
        loop {
            let parent = doc.parent(block)?;
            if parent == doc.root
                || matches!(
                    doc.kind(parent),
                    Some(BlockKindData::List { .. } | BlockKindData::Column { .. })
                )
            {
                return Some(block);
            }
            block = parent;
        }
    }

    pub(crate) fn on_pick_up_blocks(
        &mut self,
        _: &PickUpBlocks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pick_up_blocks(window, cx);
    }

    pub(crate) fn on_select_block(
        &mut self,
        _: &SelectBlock,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let BlockSelection::Text { head, .. } = *self.model.selection() else {
            // Blocks or cells selected already: Esc is the app's.
            cx.propagate();
            return;
        };
        let Some(block) = self.selectable_block(head.block) else {
            cx.propagate();
            return;
        };
        self.end_composition();
        let _ = self.model.set_selection(BlockSelection::Blocks {
            anchor: block,
            head: block,
        });
        self.selection_changed(cx);
    }

    /// Enter with blocks selected: back into the text, at the end of the selection's head.
    fn edit_selected_block(&mut self, cx: &mut Context<Self>) -> bool {
        let BlockSelection::Blocks { head, .. } = *self.model.selection() else {
            return false;
        };
        let at = self.model.doc.last_leaf_in(head);
        let _ = self.model.set_selection(BlockSelection::caret(at));
        self.selection_changed(cx);
        true
    }

    fn collapse_blocks(&mut self, forward: bool, cx: &mut Context<Self>) -> bool {
        if !matches!(
            self.model.selection(),
            BlockSelection::Blocks { .. } | BlockSelection::Cells { .. }
        ) {
            return false;
        }
        // A selection that can't be resolved collapses nowhere: the key
        // falls through to its ordinary handling instead of doing nothing.
        let Ok(range) = self.model.doc.resolve_selection(self.model.selection()) else {
            return false;
        };
        let target = if forward { range.end } else { range.start };
        self.move_to(target, false, cx);
        true
    }

    fn head_anchor(&self) -> Option<(BlockPosition, BlockPosition)> {
        match self.model.selection() {
            BlockSelection::Text { anchor, head } => Some((*anchor, *head)),
            BlockSelection::Blocks { .. } => None,
            BlockSelection::Cells { anchor, head } => {
                Some((BlockPosition::new(*anchor, 0), BlockPosition::new(*head, 0)))
            }
        }
    }

    fn move_to(&mut self, head: BlockPosition, extend: bool, cx: &mut Context<Self>) {
        let anchor = match (extend, self.head_anchor()) {
            (true, Some((anchor, _))) => anchor,
            _ => head,
        };
        self.end_composition();
        // A drag or Shift+arrow from one cell into another of the same table
        // selects cells, not text.
        let doc = &self.model.doc;
        let selection = match (
            super::table::table_of(doc, anchor.block),
            super::table::table_of(doc, head.block),
        ) {
            (Some(a), Some(b)) if a == b && anchor.block != head.block => BlockSelection::Cells {
                anchor: anchor.block,
                head: head.block,
            },
            _ => BlockSelection::Text { anchor, head },
        };
        let _ = self.model.set_selection(selection);
        self.selection_changed(cx);
    }

    /// One grapheme left/right, crossing leaf boundaries in document order.
    pub(crate) fn step_horizontal(&self, pos: BlockPosition, forward: bool) -> BlockPosition {
        let doc = &self.model.doc;
        let len = doc.leaf_len(pos.block).unwrap_or(0);
        if let Some(code) = doc.plain(pos.block) {
            let next = if forward {
                code[pos.offset..]
                    .chars()
                    .next()
                    .map(|c| pos.offset + c.len_utf8())
            } else {
                code[..pos.offset]
                    .chars()
                    .next_back()
                    .map(|c| pos.offset - c.len_utf8())
            };
            if let Some(offset) = next {
                return BlockPosition::new(pos.block, offset);
            }
        } else if let Some(inline) = doc.inline(pos.block) {
            let next = if forward {
                inline.next_grapheme(pos.offset)
            } else {
                inline.prev_grapheme(pos.offset)
            };
            if let Some(offset) = next.filter(|o| *o != pos.offset) {
                return BlockPosition::new(pos.block, offset);
            }
        } else if forward && pos.offset == 0 {
            return BlockPosition::new(pos.block, 1);
        } else if !forward && pos.offset == 1 {
            return BlockPosition::new(pos.block, 0);
        }
        let leaves = doc.leaves();
        let Some(ix) = leaves.iter().position(|id| *id == pos.block) else {
            return pos;
        };
        let neighbour = if forward {
            leaves.get(ix + 1)
        } else {
            ix.checked_sub(1).and_then(|i| leaves.get(i))
        };
        match neighbour {
            Some(id) if forward => BlockPosition::new(*id, 0),
            Some(id) => BlockPosition::new(*id, doc.leaf_len(*id).unwrap_or(0)),
            None => BlockPosition::new(pos.block, if forward { len } else { 0 }),
        }
    }

    /// The next word boundary from `pos` (skip spaces, then a word); at a
    /// leaf edge, one step into the neighbouring leaf.
    fn step_word(&self, pos: BlockPosition, forward: bool) -> BlockPosition {
        let Some(text) = self.model.doc.leaf_text(pos.block) else {
            return self.step_horizontal(pos, forward);
        };
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let mut offset = pos.offset;
        if forward {
            let rest = &text[offset..];
            let mut it = rest.char_indices().peekable();
            while let Some((_, c)) = it.peek().copied()
                && !is_word(c)
            {
                it.next();
            }
            while let Some((_, c)) = it.peek().copied()
                && is_word(c)
            {
                it.next();
            }
            offset += it.peek().map(|(i, _)| *i).unwrap_or(rest.len());
        } else {
            let before = &text[..offset];
            let mut it = before.char_indices().rev().peekable();
            while let Some((_, c)) = it.peek().copied()
                && !is_word(c)
            {
                it.next();
            }
            let mut start = it.peek().map(|(i, c)| i + c.len_utf8()).unwrap_or(0);
            while let Some((i, c)) = it.peek().copied()
                && is_word(c)
            {
                start = i;
                it.next();
            }
            offset = if start < offset { start } else { 0 };
        }
        if offset == pos.offset {
            return self.step_horizontal(pos, forward);
        }
        self.model.doc.clamp(BlockPosition::new(pos.block, offset))
    }

    fn word(&mut self, forward: bool, extend: bool, cx: &mut Context<Self>) {
        if self.collapse_blocks(forward, cx) {
            return;
        }
        let Some((_, head)) = self.head_anchor() else {
            return;
        };
        self.goal_x = None;
        let next = self.step_word(head, forward);
        self.move_to(next, extend, cx);
    }

    pub(crate) fn on_move_word_left(
        &mut self,
        _: &MoveWordLeft,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.word(false, false, cx);
    }
    pub(crate) fn on_move_word_right(
        &mut self,
        _: &MoveWordRight,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.word(true, false, cx);
    }
    pub(crate) fn on_select_word_left(
        &mut self,
        _: &SelectWordLeft,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.word(false, true, cx);
    }
    pub(crate) fn on_select_word_right(
        &mut self,
        _: &SelectWordRight,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.word(true, true, cx);
    }

    fn horizontal(&mut self, forward: bool, extend: bool, cx: &mut Context<Self>) {
        if self.collapse_blocks(forward, cx) {
            return;
        }
        let Some((anchor, head)) = self.head_anchor() else {
            return;
        };
        self.goal_x = None;
        // Collapsing a range moves to its edge, like every text field.
        if !extend && anchor != head {
            let ord = self.model.doc.cmp_positions(anchor, head).ok();
            let pick_head = matches!(
                (forward, ord),
                (true, Some(std::cmp::Ordering::Less)) | (false, Some(std::cmp::Ordering::Greater))
            );
            let target = if pick_head { head } else { anchor };
            return self.move_to(target, false, cx);
        }
        let next = self.step_horizontal(head, forward);
        self.move_to(next, extend, cx);
    }

    fn vertical(&mut self, down: bool, extend: bool, cx: &mut Context<Self>) {
        if self.step_blocks(down, extend, cx) {
            return;
        }
        if self.collapse_blocks(down, cx) {
            return;
        }
        let Some((_, head)) = self.head_anchor() else {
            return;
        };
        let leaves = self.snapshot().leaves.clone();
        let Some(ix) = leaves.iter().position(|l| l.block == head.block) else {
            return;
        };
        // The model-adjacent caret leaf, which may be culled (no geometry).
        let adjacent = if down {
            leaves.get(ix + 1)
        } else {
            ix.checked_sub(1).and_then(|i| leaves.get(i))
        };
        let frame = self.frame.clone();
        let frame = frame.borrow();
        let laid_out = frame.caret_bounds(head, self.style.caret_width());
        let x = laid_out.map(|caret| *self.goal_x.get_or_insert(caret.origin.x));
        let visual = x.and_then(|x| frame.vertical(head, x, down));
        let target = match (visual, adjacent) {
            // Within the block, or into the laid-out adjacent leaf.
            (Some(t), _) if t.block == head.block => t,
            // Down past a table's last row leaves the table (D13).
            _ if down && !extend && self.model.in_last_table_row() => {
                drop(frame);
                self.edit(
                    EditOrigin::Command("table_exit"),
                    |m| m.exit_table().map(|_| ()),
                    cx,
                );
                return;
            }
            (Some(t), Some(next)) if t.block == next.block => t,
            // Up/down inside a table goes to the cell above/below (cells of
            // one table are laid out together).
            (Some(t), _)
                if super::table::table_of(&self.model.doc, head.block).is_some_and(|table| {
                    super::table::table_of(&self.model.doc, t.block) == Some(table)
                }) =>
            {
                t
            }
            // Into a culled (or not yet laid-out) leaf: model fallback.
            (_, Some(next)) => {
                let offset = if down { 0 } else { next.len };
                BlockPosition::new(next.block, offset)
            }
            (_, None) if down && self.model.doc.plain(head.block).is_some() && !extend => {
                drop(frame);
                self.edit(
                    EditOrigin::Command("exit_code_block"),
                    |m| m.exit_code_block().map(|_| ()),
                    cx,
                );
                return;
            }
            (_, None) => {
                let doc = &self.model.doc;
                if down {
                    doc.last_caret()
                } else {
                    doc.first_caret()
                }
            }
        };
        drop(frame);
        let goal = self.goal_x;
        self.move_to(self.model.doc.clamp(target), extend, cx);
        self.goal_x = goal;
    }

    /// Home/End: the visual (soft-wrapped) line from the last frame, else
    /// the block edge.
    fn line_edge(&mut self, end: bool, extend: bool, cx: &mut Context<Self>) {
        if self.collapse_blocks(end, cx) {
            return;
        }
        let Some((_, head)) = self.head_anchor() else {
            return;
        };
        let target = self.visual_line_edge(head, end);
        self.goal_x = None;
        self.move_to(target, extend, cx);
    }

    /// Start or end of the visual (soft-wrapped) line holding `head`; the
    /// leaf's edge when it has no geometry.
    fn visual_line_edge(&self, head: BlockPosition, end: bool) -> BlockPosition {
        let visual = self.frame.borrow().line_edge(head, end);
        // End at a soft wrap: the line's end index is also the next line's
        // start, where the caret would draw. Stay before the wrap point.
        let visual = visual.map(|pos| {
            if !end || pos.block != head.block {
                return pos;
            }
            let frame = self.frame.borrow();
            let (Some(leaf), Some(inline)) =
                (frame.leaf(pos.block), self.model.doc.inline(pos.block))
            else {
                return pos;
            };
            let line_y = leaf.caret_point(head.offset).y;
            if pos.offset < inline.len() && leaf.caret_point(pos.offset).y > line_y {
                let prev = inline.prev_grapheme(pos.offset).unwrap_or(pos.offset);
                BlockPosition::new(pos.block, prev)
            } else {
                pos
            }
        });
        let target = visual.unwrap_or_else(|| {
            let offset = if end {
                self.model.doc.leaf_len(head.block).unwrap_or(0)
            } else {
                0
            };
            BlockPosition::new(head.block, offset)
        });
        self.model.doc.clamp(target)
    }

    /// Where a D21 line delete stops: the visual line edge in text, the code
    /// line (between newlines) in a code block; always inside `head`'s leaf.
    fn delete_line_target(&self, head: BlockPosition, end: bool) -> BlockPosition {
        if let Some(code) = self.model.doc.plain(head.block) {
            let offset = if end {
                code[head.offset..]
                    .find('\n')
                    .map_or(code.len(), |i| head.offset + i)
            } else {
                code[..head.offset].rfind('\n').map_or(0, |i| i + 1)
            };
            return BlockPosition::new(head.block, offset);
        }
        let target = self.visual_line_edge(head, end);
        if target.block == head.block {
            target
        } else {
            head
        }
    }

    /// Where a D21 word delete stops: the word motion's boundary, but never
    /// past an inline atom (an adjacent atom is deleted on its own), and
    /// never outside `head`'s leaf.
    fn delete_word_target(&self, head: BlockPosition, forward: bool) -> BlockPosition {
        use super::inline::ATOM_CHAR;
        let Some(text) = self.model.doc.leaf_text(head.block) else {
            return head;
        };
        let adjacent = if forward {
            text[head.offset..].chars().next()
        } else {
            text[..head.offset].chars().next_back()
        };
        let atom = ATOM_CHAR.len_utf8();
        match adjacent {
            None => return head,
            Some(ATOM_CHAR) if forward => {
                return BlockPosition::new(head.block, head.offset + atom);
            }
            Some(ATOM_CHAR) => return BlockPosition::new(head.block, head.offset - atom),
            Some(_) => {}
        }
        let step = self.step_word(head, forward);
        if step.block != head.block {
            return head;
        }
        let offset = if forward {
            text[head.offset..step.offset]
                .find(ATOM_CHAR)
                .map_or(step.offset, |i| head.offset + i)
        } else {
            text[step.offset..head.offset]
                .rfind(ATOM_CHAR)
                .map_or(step.offset, |i| step.offset + i + atom)
        };
        self.model.doc.clamp(BlockPosition::new(head.block, offset))
    }

    /// D21: delete a word or to the line edge. A range (or block / cell
    /// selection) deletes just the selection; at the leaf's edge it is a
    /// plain Backspace / Delete, except in a table cell, where it does
    /// nothing.
    fn delete_by(&mut self, line: bool, forward: bool, cx: &mut Context<Self>) {
        self.end_composition();
        if self.readonly {
            return;
        }
        let origin = if forward {
            EditOrigin::DeleteForward
        } else {
            EditOrigin::Backspace
        };
        let head = match self.model.selection() {
            BlockSelection::Text { anchor, head } if anchor == head => *head,
            _ => return self.edit(origin, |m| m.delete(forward), cx),
        };
        let target = if line {
            self.delete_line_target(head, forward)
        } else {
            self.delete_word_target(head, forward)
        };
        if line {
            self.model.break_coalescing();
        }
        if target == head {
            if super::table::table_of(&self.model.doc, head.block).is_none() {
                self.edit(origin, |m| m.delete(forward), cx);
            }
        } else {
            let origin = if forward {
                EditOrigin::WordDelete
            } else {
                EditOrigin::WordBackspace
            };
            self.edit(origin, |m| m.delete_span(target, head, forward), cx);
        }
        if line {
            self.model.break_coalescing();
        }
    }

    /// D21 Option+Up/Down: the start / end of the block, or of the previous
    /// / next one when already there.
    fn paragraph_edge(&mut self, forward: bool, extend: bool, cx: &mut Context<Self>) {
        if self.collapse_blocks(forward, cx) {
            return;
        }
        let Some((_, head)) = self.head_anchor() else {
            return;
        };
        let doc = &self.model.doc;
        let len = doc.leaf_len(head.block).unwrap_or(0);
        let mut pos = head;
        if (forward && pos.offset >= len) || (!forward && pos.offset == 0) {
            pos = self.step_horizontal(pos, forward);
        }
        let offset = if forward {
            doc.leaf_len(pos.block).unwrap_or(0)
        } else {
            0
        };
        let target = doc.clamp(BlockPosition::new(pos.block, offset));
        self.goal_x = None;
        self.move_to(target, extend, cx);
    }

    pub(crate) fn on_delete_word_left(
        &mut self,
        _: &DeleteWordLeft,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_by(false, false, cx);
    }
    pub(crate) fn on_delete_word_right(
        &mut self,
        _: &DeleteWordRight,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_by(false, true, cx);
    }
    pub(crate) fn on_delete_to_line_start(
        &mut self,
        _: &DeleteToLineStart,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_by(true, false, cx);
    }
    pub(crate) fn on_delete_to_line_end(
        &mut self,
        _: &DeleteToLineEnd,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_by(true, true, cx);
    }
    pub(crate) fn on_move_paragraph_start(
        &mut self,
        _: &MoveParagraphStart,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.paragraph_edge(false, false, cx);
    }
    pub(crate) fn on_move_paragraph_end(
        &mut self,
        _: &MoveParagraphEnd,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.paragraph_edge(true, false, cx);
    }
    pub(crate) fn on_select_paragraph_start(
        &mut self,
        _: &SelectParagraphStart,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.paragraph_edge(false, true, cx);
    }
    pub(crate) fn on_select_paragraph_end(
        &mut self,
        _: &SelectParagraphEnd,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.paragraph_edge(true, true, cx);
    }

    /// The link drawn under the window point `at`: its leaf, byte range
    /// and url.
    pub fn link_at(&self, at: Point<Pixels>) -> Option<(BlockId, Range<usize>, SharedString)> {
        let pos = {
            let frame = self.frame.borrow();
            let pos = frame.hit_test(at)?;
            if !frame.leaf(pos.block)?.bounds().contains(&at) {
                return None;
            }
            pos
        };
        let inline = self.model.doc.inline(pos.block)?;
        let url = inline.mark_after(pos.offset)?.link.as_ref()?.url.clone();
        let range = link_extent(inline, pos.offset, &url)?;
        Some((pos.block, range, url))
    }

    /// The url of the link under the mouse, if any (D14 hover).
    pub fn hovered_link(&self) -> Option<&SharedString> {
        self.hovered_link.as_ref()
    }

    pub(crate) fn hover_at(&mut self, at: Point<Pixels>, secondary: bool, cx: &mut Context<Self>) {
        self.hover_table(at, cx);
        let url = self.link_at(at).map(|(_, _, url)| url);
        let hand = self.task_checkbox_at(at, false).is_some()
            || self.toggle_chevron_at(at, false).is_some()
            || (secondary && url.is_some());
        if hand != self.pointer_hand {
            self.pointer_hand = hand;
            cx.notify();
        }
        if url != self.hovered_link {
            self.hovered_link = url.clone();
            cx.emit(BlockEditorEvent::LinkHovered { url });
            cx.notify();
        }
    }

    /// Cmd/Ctrl+click: emit [`BlockEditorEvent::LinkClicked`] for the link
    /// under `at`. Returns whether there was one.
    pub(crate) fn follow_link_at(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        match self.link_at(at) {
            Some((_, _, url)) => {
                cx.emit(BlockEditorEvent::LinkClicked { url });
                true
            }
            None => false,
        }
    }

    /// The custom inline node (a mention, a chip) right after the caret, else right before it:
    /// for a key that opens what a click on it would.
    pub fn custom_at_caret(&self) -> Option<super::CustomNode> {
        let caret = self.model.caret()?;
        let inline = self.model.doc.inline(caret.block)?;
        let at = |offset: usize| {
            inline.atoms().iter().find_map(|(o, atom)| match atom {
                super::inline::InlineAtom::Custom(node) if *o == offset => Some(node.clone()),
                _ => None,
            })
        };
        at(caret.offset).or_else(|| inline.prev_grapheme(caret.offset).and_then(at))
    }

    /// The url of the link at the caret (or the selection start).
    pub fn link_at_caret(&self) -> Option<SharedString> {
        self.link_range_at_caret().map(|(_, _, url)| url)
    }

    fn link_range_at_caret(&self) -> Option<(BlockId, Range<usize>, SharedString)> {
        let head = match &self.model.selection {
            BlockSelection::Text { anchor, head } => {
                if anchor.block == head.block && anchor.offset < head.offset {
                    *anchor
                } else {
                    *head
                }
            }
            _ => return None,
        };
        let inline = self.model.doc.inline(head.block)?;
        let mark = inline
            .mark_after(head.offset)
            .filter(|m| m.link.is_some())
            .or_else(|| inline.mark_before(head.offset))?;
        let url = mark.link.as_ref()?.url.clone();
        let probe = if inline
            .mark_after(head.offset)
            .is_some_and(|m| m.link.is_some())
        {
            head.offset
        } else {
            head.offset.checked_sub(1)?
        };
        let range = link_extent(inline, probe, &url)?;
        Some((head.block, range, url))
    }

    /// Cmd/Ctrl+K: ask the host for its link popover.
    pub fn request_link_edit(&mut self, cx: &mut Context<Self>) {
        if self.readonly {
            return;
        }
        let url = self.link_at_caret();
        cx.emit(BlockEditorEvent::EditLinkRequested { url });
    }

    pub(crate) fn on_edit_link(&mut self, _: &EditLink, _: &mut Window, cx: &mut Context<Self>) {
        self.request_link_edit(cx);
    }

    /// Add, change (`Some(url)`) or remove (`None`) the link on the
    /// selection, or on the whole link at a collapsed caret. One undo step.
    pub fn set_link(&mut self, url: Option<&str>, cx: &mut Context<Self>) {
        if self.readonly {
            return;
        }
        let collapsed = matches!(
            &self.model.selection,
            BlockSelection::Text { anchor, head } if anchor == head
        );
        if collapsed && let Some((block, range, _)) = self.link_range_at_caret() {
            let _ = self.model.set_selection(BlockSelection::Text {
                anchor: BlockPosition::new(block, range.start),
                head: BlockPosition::new(block, range.end),
            });
        } else if collapsed {
            return;
        }
        let change = match url.map(str::trim).filter(|u| !u.is_empty()) {
            Some(url) => super::marks::MarkChange::new().with_link(url.to_string(), None),
            None => super::marks::MarkChange::new().clear(MarkKind::Link),
        };
        self.model.break_coalescing();
        let _ = self.run(EditorCommand::ApplyMark(change), cx);
        self.model.break_coalescing();
    }

    /// The task checkbox drawn left of a task item's first line under
    /// `at`: the item's text leaf and whether it is checked.
    /// Mouse-down on a task checkbox: toggle it, leaving the caret and
    /// selection alone. Returns whether it was one.
    pub(crate) fn click_checkbox(
        &mut self,
        at: Point<Pixels>,
        touch: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.task_checkbox_at(at, touch) {
            Some((leaf, checked)) if !self.readonly => {
                self.end_composition();
                self.dragging = false;
                self.set_task_checked(leaf, !checked, cx);
                true
            }
            _ => false,
        }
    }

    /// A click in a toggle's chevron gutter opens or closes it, without
    /// moving the caret. Returns whether there was one.
    pub(crate) fn click_toggle(
        &mut self,
        at: Point<Pixels>,
        touch: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((toggle, open)) = self.toggle_chevron_at(at, touch) else {
            return false;
        };
        self.end_composition();
        self.dragging = false;
        self.model.break_coalescing();
        let _ = self.run(
            EditorCommand::SetToggleOpen {
                block: toggle,
                open: !open,
            },
            cx,
        );
        self.model.break_coalescing();
        true
    }

    /// The toggle whose chevron gutter (left of its summary's first line) is
    /// under `at`, and whether it's open. By `touch`, a finger's target: 44 points each way
    /// around the chevron, reaching out into the margin, never into the text.
    pub(crate) fn toggle_chevron_at(
        &self,
        at: Point<Pixels>,
        touch: bool,
    ) -> Option<(BlockId, bool)> {
        use super::kind::BlockKindData;
        let frame = self.frame.borrow();
        // As wide as the gutter `surfaces::toggle_container` draws.
        let gutter = frame.rem_size * super::surfaces::TOGGLE_GUTTER_REMS;
        frame.leaves.iter().find_map(|leaf| {
            let b = leaf.bounds();
            if !beside_first_line(at, b, leaf.line_height(), gutter, touch) {
                return None;
            }
            let (toggle, index) = self.model.doc.index_in_parent(leaf.info.block)?;
            match self.model.doc.kind(toggle) {
                Some(BlockKindData::Toggle { open }) if index == 0 => Some((toggle, *open)),
                _ => None,
            }
        })
    }

    /// The text position drawn nearest the window point `at`, as a click there would put the
    /// caret (`None` before the first frame). For a host's selection handles.
    pub fn position_at(&self, at: Point<Pixels>) -> Option<BlockPosition> {
        self.frame.borrow().hit_test(at)
    }

    /// The caret's box at `pos` in window coordinates, as last drawn (`None` when `pos` isn't
    /// laid out). For drawing a host's selection handles at a selection's ends.
    pub fn position_bounds(&self, pos: BlockPosition) -> Option<Bounds<Pixels>> {
        self.frame
            .borrow()
            .caret_bounds(pos, self.style.caret_width())
    }

    /// The caret's box in window coordinates, as last drawn (`None` before
    /// the first frame or with whole blocks selected). For anchoring a
    /// popup, such as a slash menu, at the caret.
    pub fn caret_bounds(&self) -> Option<Bounds<Pixels>> {
        let pos = self.model.caret()?;
        self.frame
            .borrow()
            .caret_bounds(pos, self.style.caret_width())
    }

    /// Each top-level block drawn in the last frame, in document order, with
    /// the union of its text's bounds in window coordinates. A block with no
    /// text (a rule, a widget, a picture drawn as a block) has the bounds it
    /// was drawn in instead. A side menu places its handles from these.
    /// Blocks scrolled out of the laid-out range are left out.
    pub fn top_level_blocks(&self) -> Vec<(BlockId, Bounds<Pixels>)> {
        self.top_level_bounds()
            .into_iter()
            .map(|(_, id, bounds)| (id, bounds))
            .collect()
    }

    /// Start dragging a top-level block from a handle the host draws, at the
    /// pointer's window position. The editor follows the pointer from here
    /// (a drop indicator in the gap, then one undoable move on release), as
    /// for its own handles. When `block` is one of several selected
    /// top-level blocks, the whole selected run is dragged and dropped
    /// together. Call it from the handle's mouse-down and stop the event
    /// there.
    pub fn begin_block_drag(&mut self, block: BlockId, at: Point<Pixels>) {
        let doc = &self.model.doc;
        let parent = doc.parent(block);
        // A top-level block, or one in a column.
        let nested = parent
            .and_then(|p| doc.kind(p))
            .is_some_and(|k| matches!(k, super::kind::BlockKindData::Column { .. }));
        if self.readonly || (parent != Some(doc.root) && !nested) {
            return;
        }
        let mut drag = BlockDrag::new(
            self.drag_run(block),
            at,
            self.content_top(),
            self.model.revision(),
        );
        drag.nested = nested;
        self.block_drag = Some(drag);
    }

    /// What pressing the top-level `block` drags: the run of selected
    /// top-level blocks when it is one of them, else `block` alone. As the
    /// first block and how many.
    fn drag_run(&self, block: BlockId) -> (BlockId, usize) {
        let doc = &self.model.doc;
        match self.model.selected_blocks() {
            Some((parent, range))
                if Some(parent) == doc.parent(block)
                    && doc.children(parent)[range.clone()].contains(&block) =>
            {
                (doc.children(parent)[range.start], range.len())
            }
            _ => (block, 1),
        }
    }

    /// The top-level blocks an active drag holds, in order.
    pub(crate) fn dragged_blocks(&self, drag: &BlockDrag) -> Vec<BlockId> {
        let doc = &self.model.doc;
        let Some(parent) = doc.parent(drag.block) else {
            return Vec::new();
        };
        let children = doc.children(parent);
        children
            .iter()
            .position(|id| *id == drag.block)
            .map(|ix| children[ix..(ix + drag.count).min(children.len())].to_vec())
            .unwrap_or_default()
    }

    /// The top of the editor's content in window y, as last drawn: content
    /// y is window y less this.
    pub(crate) fn content_top(&self) -> Pixels {
        self.frame
            .borrow()
            .content
            .map_or(Pixels::ZERO, |content| content.top())
    }

    /// The active block drag, after cancelling it if the document changed
    /// since it began: the blocks it measured may have moved or gone.
    /// Whether the pointer is pressed and dragging out a text selection.
    pub fn is_selecting(&self) -> bool {
        self.dragging
    }

    /// Whether a block is being dragged: pressed on a handle (see [`Self::begin_block_drag`]) and
    /// moved far enough to have started.
    pub fn is_dragging_block(&self) -> bool {
        self.block_drag.is_some_and(|drag| drag.active)
    }

    pub(crate) fn live_block_drag(&mut self) -> Option<BlockDrag> {
        let drag = self.block_drag?;
        if drag.revision != self.model.revision() {
            self.block_drag = None;
            self.reorder.cancel_drag();
            return None;
        }
        Some(drag)
    }

    pub(crate) fn task_checkbox_at(
        &self,
        at: Point<Pixels>,
        touch: bool,
    ) -> Option<(BlockId, bool)> {
        use super::kind::BlockKindData;
        use gpui::px;
        let frame = self.frame.borrow();
        frame.leaves.iter().find_map(|leaf| {
            let b = leaf.bounds();
            let line = px(28.).min(b.size.height);
            if !beside_first_line(at, b, line, px(28.), touch) {
                return None;
            }
            let block = leaf.info.block;
            let (item, index) = self.model.doc.index_in_parent(block)?;
            match self.model.doc.kind(item) {
                Some(BlockKindData::ListItem {
                    checked: Some(c), ..
                }) if index == 0 => Some((block, *c)),
                _ => None,
            }
        })
    }

    /// Mouse: place or extend the caret at a window point.
    /// A press at `at`: in the margin beside the blocks (left or right of all of them), a drag
    /// from it sweeps blocks into a selection ([`Self::sweep_to`]).
    pub(crate) fn arm_sweep(&mut self, at: Point<Pixels>) {
        let tops = self.top_level_bounds();
        let left = tops.iter().map(|(_, _, b)| b.left()).reduce(Pixels::min);
        let right = tops.iter().map(|(_, _, b)| b.right()).reduce(Pixels::max);
        self.sweep = match (left, right) {
            (Some(left), Some(right)) if at.x < left || at.x > right => Some(at),
            _ => None,
        };
    }

    /// The pointer, pressed in the margin, is at `at`: once it has moved, the top-level blocks
    /// between where it pressed and here are selected whole. Returns whether the move was the
    /// sweep's.
    pub(crate) fn sweep_to(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(start) = self.sweep else {
            return false;
        };
        if (at.y - start.y).abs() < gpui::px(4.) {
            return true;
        }
        let (top, bottom) = (start.y.min(at.y), start.y.max(at.y));
        let swept: Vec<BlockId> = self
            .top_level_bounds()
            .into_iter()
            .filter(|(_, _, b)| b.bottom() >= top && b.top() <= bottom)
            .map(|(_, id, _)| id)
            .collect();
        let (Some(first), Some(last)) = (swept.first(), swept.last()) else {
            return true;
        };
        // From where it pressed toward the pointer.
        let (anchor, head) = if at.y >= start.y {
            (*first, *last)
        } else {
            (*last, *first)
        };
        let selection = BlockSelection::Blocks { anchor, head };
        if self.model.selection() != &selection {
            self.end_composition();
            let _ = self.model.set_selection(selection);
            self.selection_changed(cx);
        }
        true
    }

    pub(crate) fn end_sweep(&mut self) {
        self.sweep = None;
    }

    pub(crate) fn mouse_at(&mut self, at: Point<Pixels>, extend: bool, cx: &mut Context<Self>) {
        // Block handle: a click in the left edge beside a table or code
        // block (left of its text) selects the block as a node.
        if !extend && let Some(block) = self.block_handle_at(at) {
            self.goal_x = None;
            self.end_composition();
            let _ = self.model.set_selection(BlockSelection::Blocks {
                anchor: block,
                head: block,
            });
            self.dragging = false;
            self.selection_changed(cx);
            return;
        }
        let hit = self.frame.borrow().hit_test(at);
        // A click on an inline atom selects the whole atom (#3113).
        if !extend && let Some(pos) = hit.and_then(|pos| self.atom_under(pos, at)) {
            self.goal_x = None;
            self.end_composition();
            let _ = self.model.set_selection(BlockSelection::Text {
                anchor: pos,
                head: BlockPosition::new(
                    pos.block,
                    pos.offset + super::inline::ATOM_CHAR.len_utf8(),
                ),
            });
            self.selection_changed(cx);
            return;
        }
        if let Some(pos) = hit {
            self.goal_x = None;
            let pos = self.model.doc.clamp(pos);
            self.move_to(pos, extend, cx);
        }
    }

    /// Double-click: the word at the caret; triple-click: the whole block.
    pub(crate) fn select_unit(&mut self, block: bool, cx: &mut Context<Self>) {
        let Some(caret) = self.model.caret() else {
            return;
        };
        let Some(text) = self.model.doc.leaf_text(caret.block) else {
            return;
        };
        let range = if block {
            0..text.len()
        } else {
            match crate::support::word_range_at(text, caret.offset) {
                Some(r) => r,
                None => return,
            }
        };
        let _ = self.model.set_selection(BlockSelection::Text {
            anchor: BlockPosition::new(caret.block, range.start),
            head: BlockPosition::new(caret.block, range.end),
        });
        self.dragging = false;
        self.selection_changed(cx);
    }

    /// Top-level blocks with laid-out geometry, in document order, with the
    /// union of their leaves' bounds, or for a block with no leaves the
    /// bounds it was drawn in (D22).
    pub(crate) fn top_level_bounds(&self) -> Vec<(usize, BlockId, Bounds<Pixels>)> {
        let doc = &self.model.doc;
        let frame = self.frame.borrow();
        let children = doc.children(doc.root);
        let mut out: Vec<(usize, BlockId, Bounds<Pixels>)> = Vec::new();
        for leaf in &frame.leaves {
            let path = doc.path(leaf.info.block);
            let Some(top) = path.get(1).copied() else {
                continue;
            };
            let Some(ix) = children.iter().position(|c| *c == top) else {
                continue;
            };
            let b = leaf.visible_bounds();
            match out.iter_mut().find(|(_, id, _)| *id == top) {
                Some(entry) => entry.2 = entry.2.union(&b),
                None => out.push((ix, top, b)),
            }
        }
        // Blocks with no text, as rules and widgets: the unit they were
        // drawn as. A unit is a top-level block, or a chunk of a long list
        // named by its first item.
        let with_text = out.len();
        for (unit, b) in &frame.units {
            let Some(top) = doc.path(*unit).get(1).copied() else {
                continue;
            };
            if out[..with_text].iter().any(|(_, id, _)| *id == top) {
                continue;
            }
            let Some(ix) = children.iter().position(|c| *c == top) else {
                continue;
            };
            match out[with_text..].iter_mut().find(|(_, id, _)| *id == top) {
                Some(entry) => entry.2 = entry.2.union(b),
                None => out.push((ix, top, *b)),
            }
        }
        out.sort_by_key(|(ix, _, _)| *ix);
        out
    }

    /// Where each column of the top-level columns block `columns` was last drawn: the union of
    /// its lines', in window coordinates, in order. Empty for any other block, or columns not
    /// drawn.
    pub fn column_bounds(&self, columns: BlockId) -> Vec<(BlockId, Bounds<Pixels>)> {
        use super::kind::BlockKindData;
        let doc = &self.model.doc;
        let ids = doc.children(columns);
        if doc.kind(columns) != Some(&BlockKindData::Columns) {
            return Vec::new();
        }
        let frame = self.frame.borrow();
        let mut out: Vec<(BlockId, Option<Bounds<Pixels>>)> =
            ids.iter().map(|id| (*id, None)).collect();
        for leaf in &frame.leaves {
            let path = doc.path(leaf.info.block);
            if path.get(1) != Some(&columns) {
                continue;
            }
            let Some(column) = path.get(2) else {
                continue;
            };
            if let Some((_, bounds)) = out.iter_mut().find(|(id, _)| id == column) {
                let b = leaf.visible_bounds();
                *bounds = Some(bounds.map_or(b, |a| a.union(&b)));
            }
        }
        out.into_iter()
            .filter_map(|(id, b)| Some((id, b?)))
            .collect()
    }

    /// Where `drag`'s blocks drop beside or among others, if anywhere: a top-level drag only
    /// once the pointer has gone sideways (a block dragged straight up or down from its handle
    /// passes over the others' edges); one out of a column, wherever it is.
    fn side_target_of(
        &self,
        drag: &BlockDrag,
        held: &[BlockId],
    ) -> Option<super::side_drop::Target> {
        let sideways = (drag.at.x - drag.start.x).abs() >= gpui::px(24.);
        (drag.nested || sideways)
            .then(|| self.side_target(held, drag.at, drag.nested))
            .flatten()
    }

    /// The line that shows where dragged blocks would drop beside or among others, in window
    /// coordinates, while a drag has one.
    pub(crate) fn drop_line(&self) -> Option<Bounds<Pixels>> {
        let drag = self.block_drag?;
        drag.active.then_some(drag.side?.line)
    }

    /// D22: the top-level table or code block whose edge handle
    /// (`block_handle_at`) is under `at`; only those can be dragged.
    pub(crate) fn drag_handle_at(&self, at: Point<Pixels>) -> Option<BlockId> {
        if self.readonly {
            return None;
        }
        let block = self.block_handle_at(at)?;
        let doc = &self.model.doc;
        // A code block's handle is its leaf; tables report the table.
        let top = doc.path(block).get(1).copied()?;
        (top == block).then_some(block)
    }

    /// D22: mouse-down on a handle arms a drag (the click itself is handled
    /// as before).
    pub(crate) fn arm_block_drag(&mut self, at: Point<Pixels>) {
        let (top, revision) = (self.content_top(), self.model.revision());
        self.block_drag = self
            .drag_handle_at(at)
            .map(|block| BlockDrag::new(self.drag_run(block), at, top, revision));
    }

    /// Starts `drag` for real: the pointer (or finger) has gone far enough, or a block was
    /// lifted in place ([`Self::lift_block`]). Its blocks are selected, and the others are
    /// measured for the slot the drag opens.
    pub(crate) fn activate_block_drag(&mut self, drag: &mut BlockDrag, cx: &mut Context<Self>) {
        drag.active = true;
        self.dragging = false;
        self.end_composition();
        // The dragged blocks are selected; a selection of exactly them stays as it is.
        let held = self.dragged_blocks(drag);
        let doc = &self.model.doc;
        let kept = self
            .model
            .selected_blocks()
            .is_some_and(|(parent, range)| doc.children(parent).get(range) == Some(&held[..]));
        if let (Some(first), Some(last)) = (held.first(), held.last())
            && !kept
        {
            let _ = self.model.set_selection(BlockSelection::Blocks {
                anchor: *first,
                head: *last,
            });
        }
        self.selection_changed(cx);
        // The middles of the blocks' text as drawn now, in content y: the pointer passing
        // one moves it.
        // Blocks out of a column don't slide the top level's aside.
        if !drag.nested {
            let top = self.content_top();
            let middles = self
                .top_level_bounds()
                .into_iter()
                .map(|(_, id, b)| (id, f32::from(b.center().y - top)))
                .collect();
            self.reorder.begin_drag(middles);
        }
    }

    /// D22: pointer moved with the button down. Returns whether a block
    /// drag owns the move (no text selection then).
    pub(crate) fn block_drag_to(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        use gpui::px;
        let Some(mut drag) = self.live_block_drag() else {
            return false;
        };
        // The keyboard's steps set where it drops; its pointer only moves the blocks.
        if drag.by_keys {
            drag.at = at;
            drag.moved = crate::clock::Instant::now();
            self.block_drag = Some(drag);
            cx.notify();
            return true;
        }
        if !drag.active {
            let d = at - drag.start;
            if d.x.abs().max(d.y.abs()) < px(4.) {
                return false;
            }
            self.activate_block_drag(&mut drag, cx);
        }
        // The pointer's speed, weighted toward the latest move, for the drop to start at.
        let now = crate::clock::Instant::now();
        let dt = now.duration_since(drag.moved).as_secs_f32();
        if dt > 0.0005 {
            let speed = f32::from(at.y - drag.at.y) / dt;
            drag.velocity = if dt > 0.1 {
                speed
            } else {
                0.6 * speed + 0.4 * drag.velocity
            };
        }
        drag.at = at;
        drag.moved = now;
        let held = self.dragged_blocks(&drag);
        drag.side = self.side_target_of(&drag, &held);
        drag.drop = if drag.nested {
            None
        } else {
            self.reorder.drop_gap(&drag.dragged(self.content_top()))
        };
        self.block_drag = Some(drag);
        cx.notify();
        true
    }

    /// Whether `at` is on a line's text: in a text block's lines, not past the end of a short
    /// one. Left of the text (the gutter, a list's bullet), past a line's end, or on a block
    /// without text (a picture, a divider, a widget), it isn't.
    pub(crate) fn on_text(&self, at: Point<Pixels>) -> bool {
        let frame = self.frame.borrow();
        let Some(leaf) = frame
            .leaves
            .iter()
            .find(|l| l.visible_bounds().contains(&at))
        else {
            return false;
        };
        let pos = BlockPosition::new(leaf.info.block, leaf.offset_at(at));
        let end = frame
            .line_edge(pos, true)
            .and_then(|end| Some(frame.leaf(end.block)?.caret_point(end.offset)));
        end.is_none_or(|end| at.x <= end.x + gpui::px(4.))
    }

    /// A long press began at `at`: off the text (see [`Self::on_text`]), a move then lifts the
    /// block under it ([`Self::touch_moved`]); on the text, a move extends the word selection,
    /// as iOS does.
    pub(crate) fn touch_pressed(&mut self, at: Point<Pixels>) {
        self.touch_lifts = !self.readonly && !self.on_text(at);
    }

    /// A long-pressed finger moved from `start` to `at`. When the press was off the text, past
    /// [`TOUCH_LIFT`] from it the top-level block under the press lifts and follows the finger,
    /// as a block dragged by its handle does, and drops where the finger lets go
    /// ([`Self::touch_ended`]). Returns whether the move is the block's; else it's the
    /// selection's, as before.
    pub(crate) fn touch_moved(
        &mut self,
        start: Point<Pixels>,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> super::dnd::Moved {
        use super::dnd::Moved;
        // Lifted: gpui-dnd follows the finger.
        if self.block_drag.is_some_and(|d| d.by_touch) {
            return Moved::Taken;
        }
        if !self.touch_lifts {
            return Moved::Selection;
        }
        let d = at - start;
        if f32::from(d.x).hypot(f32::from(d.y)) <= TOUCH_LIFT {
            return Moved::Taken;
        }
        let Some(top) = self
            .top_level_bounds()
            .into_iter()
            .find(|(_, _, b)| start.y >= b.top() && start.y < b.bottom())
            .map(|(_, id, _)| id)
        else {
            return Moved::Selection;
        };
        // In columns: the block under the press in the column it's in.
        let block = self.block_in_columns_at(top, start).unwrap_or(top);
        self.begin_block_drag(block, start);
        let Some(drag) = self.block_drag.as_mut() else {
            return Moved::Selection;
        };
        drag.by_touch = true;
        Moved::Begin(Box::new(self.dnd_begin(
            at,
            gpui_dnd::Backend::Touch,
            false,
            cx,
        )))
    }

    /// The block at `at` in a column of the columns block `columns`, if `at` is in one.
    fn block_in_columns_at(&self, columns: BlockId, at: Point<Pixels>) -> Option<BlockId> {
        let (column, _) = self.children_bounds(columns).into_iter().find(|(_, b)| {
            at.x >= b.left() - gpui::px(30.)
                && at.x < b.right()
                && at.y >= b.top() - gpui::px(6.)
                && at.y < b.bottom() + gpui::px(6.)
        })?;
        self.children_bounds(column)
            .into_iter()
            .find(|(_, b)| at.y >= b.top() - gpui::px(4.) && at.y < b.bottom() + gpui::px(4.))
            .map(|(id, _)| id)
    }

    /// Lifts the top-level `block` where it is, as the block sheet's Move does: it's drawn
    /// lifted, and the next finger drag anywhere moves it by as much as the finger moves
    /// (gpui-dnd's relative drag); a tap sets it down where it was.
    pub fn lift_block(&mut self, block: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self
            .top_level_bounds()
            .into_iter()
            .find(|(_, id, _)| *id == block)
            .map(|(_, _, b)| b.center())
        else {
            return;
        };
        self.begin_block_drag(block, at);
        let Some(drag) = self.block_drag.as_mut() else {
            return;
        };
        drag.by_touch = true;
        let begin = self.dnd_begin(at, gpui_dnd::Backend::Touch, true, cx);
        let editor = cx.entity();
        // gpui-dnd calls back into the editor as the drag begins: not from inside its update.
        window.defer(cx, move |window, cx| {
            super::dnd::start(&editor, begin, window, cx)
        });
        cx.notify();
    }

    /// The long-pressed finger let go (or the system took the touch): a lifted block drops where
    /// it is, or, cancelled, goes back.
    pub(crate) fn touch_ended(&mut self, cancelled: bool, cx: &mut Context<Self>) {
        if !self.block_drag.is_some_and(|d| d.by_touch) {
            return;
        }
        if cancelled {
            self.block_drag = None;
            self.reorder.cancel_drag();
            cx.notify();
        } else {
            self.finish_block_drag(cx);
        }
    }

    /// Where the pointer (or finger) dragging blocks is, while blocks are dragged: for a host
    /// that scrolls the page when it nears an edge.
    pub fn block_drag_pointer(&self) -> Option<Point<Pixels>> {
        self.block_drag.filter(|d| d.active).map(|d| d.at)
    }

    /// Goes on with a block drag at `at`, as a pointer move does: for a host that scrolled the
    /// page under a still pointer, so the drop follows.
    pub fn continue_block_drag(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.is_dragging_block() {
            self.block_drag_to(at, cx);
        }
    }

    /// D22: button released. Drops an active drag (one undo step).
    pub(crate) fn finish_block_drag(&mut self, cx: &mut Context<Self>) {
        let Some(mut drag) = self.live_block_drag() else {
            return;
        };
        self.block_drag = None;
        if drag.active {
            // Held still before letting go: nothing was thrown.
            if drag.moved.elapsed().as_secs_f32() > 0.1 {
                drag.velocity = 0.;
            }
            let held = self.dragged_blocks(&drag);
            if drag.by_keys {
                // Dropped where the keyboard's steps put it.
                self.key_drop = None;
                if !drag.nested {
                    self.reorder.release(drag.dragged(self.content_top()));
                }
            } else {
                // Scrolled since the last move: the drop is where the pointer is now.
                drag.side = self.side_target_of(&drag, &held);
                if !drag.nested {
                    let dragged = drag.dragged(self.content_top());
                    drag.drop = self.reorder.drop_gap(&dragged);
                    self.reorder.release(dragged);
                }
            }
            if let Some(target) = drag.side {
                self.model.break_coalescing();
                self.edit(
                    EditOrigin::Command("drop_blocks"),
                    |m| m.drop_run(&held, target.drop).map(|_| ()),
                    cx,
                );
                self.model.break_coalescing();
            } else if let Some(to) = drag.drop.filter(|_| !drag.nested) {
                self.model.break_coalescing();
                self.edit(
                    EditOrigin::Command("move_block_to"),
                    |m| m.move_run_to(drag.block, drag.count, to).map(|_| ()),
                    cx,
                );
                self.model.break_coalescing();
            }
            cx.notify();
        }
    }

    /// Whole-table handles: a square straddling each table frame's outer
    /// top-left corner, clear of the column grips (above the cells) and the
    /// row grips (left of the cells).
    pub(crate) fn table_handles(&self) -> Vec<(BlockId, Bounds<Pixels>)> {
        use gpui::{point, px, size};
        self.frame
            .borrow()
            .grids
            .iter()
            .map(|g| {
                let o = g.bounds.origin;
                let s = px(TABLE_HANDLE_SIZE);
                (
                    g.table,
                    Bounds::new(
                        point(o.x - px(TABLE_HANDLE_OUTSET), o.y - px(TABLE_HANDLE_OUTSET)),
                        size(s, s),
                    ),
                )
            })
            .collect()
    }

    /// The table whose corner handle (with a little slack) is under `at`.
    pub(crate) fn table_handle_at(&self, at: Point<Pixels>) -> Option<BlockId> {
        self.table_handles()
            .into_iter()
            .find(|(_, b)| b.dilate(gpui::px(2.)).contains(&at))
            .map(|(table, _)| table)
    }

    /// The table (by its corner handle) or code block (by the strip left of
    /// its text, inside the block's padding) whose handle is under `at`.
    pub(crate) fn block_handle_at(&self, at: Point<Pixels>) -> Option<BlockId> {
        use gpui::px;
        let in_edge = |b: &Bounds<Pixels>| {
            at.y >= b.top() && at.y < b.bottom() && at.x < b.left() && at.x >= b.left() - px(24.)
        };
        // Tables: only the corner handle, so the left edge stays free for
        // the row grips (no two "select" targets side by side).
        if let Some(table) = self.table_handle_at(at) {
            return Some(table);
        }
        let frame = self.frame.borrow();
        frame
            .leaves
            .iter()
            .find(|leaf| self.model.doc.plain(leaf.info.block).is_some() && in_edge(&leaf.bounds()))
            .map(|leaf| leaf.info.block)
    }

    /// The start of the inline atom drawn under the window point `at` in
    /// the leaf a hit test found.
    fn atom_under(&self, pos: BlockPosition, at: Point<Pixels>) -> Option<BlockPosition> {
        let frame = self.frame.borrow();
        let range = frame.leaf(pos.block)?.atom_at(at)?;
        Some(BlockPosition::new(pos.block, range.start))
    }

    fn toggle_mark(&mut self, kind: MarkKind, cx: &mut Context<Self>) {
        let _ = self.run(EditorCommand::ToggleMark(kind), cx);
    }

    /// The selection as clipboard text, and whether it is the editor's own
    /// inline Markdown (D17): then the copy is tagged with
    /// [`COPY_TAG`] so paste parses it back.
    fn selected_text(&self) -> (String, CopyKind) {
        if let Some(table) = self.model.cells_markdown() {
            return (table, CopyKind::Blocks);
        }
        if let Some((parent, range)) = self.model.selected_blocks() {
            let ids = &self.model.doc.children(parent)[range];
            return (
                super::serialize::join_blocks(&self.model.doc, ids),
                CopyKind::Blocks,
            );
        }
        let Ok(range) = self.model.doc.resolve_selection(self.model.selection()) else {
            return (String::new(), CopyKind::External);
        };
        // Several blocks: Markdown for the whole selection (D18).
        if range.start.block != range.end.block
            && let Some(markdown) = super::slice::selection_markdown(&self.model.doc, range)
        {
            return (markdown, CopyKind::Blocks);
        }
        let mut inline_only = true;
        let text = self
            .model
            .text_ranges(range)
            .into_iter()
            .filter_map(|(id, lo, hi)| {
                // Marks and inline atoms copy as Markdown (an image as
                // `![alt](url)`, never the U+FFFC placeholder, #3113). A
                // partial selection serializes as its own inline, so
                // delimiters are always balanced at the cut edges.
                if let Some(inline) = self.model.doc.inline(id) {
                    return Some(super::serialize::inline_markdown(&inline.slice(lo..hi)));
                }
                inline_only = false;
                let text = self.model.doc.leaf_text(id)?;
                text.get(lo..hi).map(str::to_string)
            })
            .collect::<Vec<_>>()
            .join("\n");
        (
            text,
            if inline_only {
                CopyKind::Inline
            } else {
                CopyKind::External
            },
        )
    }

    // ---- action handlers --------------------------------------------------

    pub(crate) fn on_backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        self.end_composition();
        self.edit(EditOrigin::Backspace, |m| m.delete(false), cx);
    }
    pub(crate) fn on_delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        self.end_composition();
        self.edit(EditOrigin::DeleteForward, |m| m.delete(true), cx);
    }
    pub(crate) fn on_enter(&mut self, _: &Enter, _: &mut Window, cx: &mut Context<Self>) {
        if self.readonly || self.is_composing() {
            return;
        }
        if self.submit_policy == SubmitPolicy::Enter {
            cx.emit(BlockEditorEvent::SubmitRequested);
            return;
        }
        self.newline(cx);
    }
    pub(crate) fn on_structural_enter(
        &mut self,
        _: &StructuralEnter,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.readonly || self.is_composing() {
            return;
        }
        self.newline(cx);
    }
    fn newline(&mut self, cx: &mut Context<Self>) {
        self.end_composition();
        if self.edit_selected_block(cx) {
            return;
        }
        // "```lang" then Enter: a code block.
        if !self.readonly
            && self.rule_on(RuleKind::CodeFence)
            && let Some(caret) = self.model.caret()
            && self.model.doc.kind(caret.block) == Some(&super::kind::BlockKindData::Paragraph)
            && caret.offset == self.model.doc.leaf_len(caret.block).unwrap_or(0)
            && let Some(lang) = self
                .model
                .doc
                .inline(caret.block)
                .and_then(|i| code_fence(i.text()))
        {
            self.fence_to_code_block(caret.block, lang, cx);
            return;
        }
        // Enter in a table cell (D13).
        if !self.readonly && self.model.current_cell().is_some() {
            self.model.break_coalescing();
            self.edit(
                EditOrigin::Command("table_enter"),
                |m| m.table_enter().map(|_| ()),
                cx,
            );
            self.model.break_coalescing();
            return;
        }
        // "| a | b |" then Enter at the end of a paragraph: a table.
        if !self.readonly
            && self.rule_on(RuleKind::Table)
            && let Some(caret) = self.model.caret()
            && caret.offset == self.model.doc.leaf_len(caret.block).unwrap_or(0)
            && self
                .model
                .doc
                .inline(caret.block)
                .is_some_and(|i| super::table::table_row_cells(i.text()).is_some())
        {
            let block = caret.block;
            self.model.break_coalescing();
            self.edit(
                EditOrigin::InputRule("table"),
                |m| m.paragraph_to_table(block).map(|_| ()),
                cx,
            );
            self.model.break_coalescing();
            return;
        }
        // "---" then Enter in an otherwise empty paragraph: a rule.
        if !self.readonly
            && self.rule_on(RuleKind::HorizontalRule)
            && let Some(caret) = self.model.caret()
            && self.model.doc.kind(caret.block) == Some(&super::kind::BlockKindData::Paragraph)
            && self.model.doc.inline(caret.block).map(|i| i.text()) == Some("---")
        {
            let block = caret.block;
            self.model.break_coalescing();
            self.model.history.begin_transaction();
            let _ = self.model.set_selection(BlockSelection::Text {
                anchor: BlockPosition::new(block, 0),
                head: BlockPosition::new(block, 3),
            });
            let _ = self.model.delete(false);
            let _ = self.model.paragraph_to_rule();
            self.model.history.commit_transaction();
            self.model.break_coalescing();
            self.after_edit(EditOrigin::InputRule("horizontal_rule"), cx);
            return;
        }
        self.edit(EditOrigin::Command("split_block"), |m| m.split_block(), cx);
    }
    /// Shift+Enter (Ctrl+Enter in composer mode): a cell soft break;
    /// structural Enter elsewhere, without submission.
    pub(crate) fn on_soft_break(&mut self, _: &SoftBreak, _: &mut Window, cx: &mut Context<Self>) {
        if self.readonly || self.is_composing() {
            return;
        }
        self.end_composition();
        if self.model.current_cell().is_some() {
            self.model.break_coalescing();
            self.edit(
                EditOrigin::Command("cell_soft_break"),
                |m| m.cell_soft_break().map(|_| ()),
                cx,
            );
            self.model.break_coalescing();
        } else {
            self.newline(cx);
        }
    }

    /// Cmd/Ctrl+Enter: leave a table to the block after it.
    pub(crate) fn on_exit_block(&mut self, _: &ExitBlock, _: &mut Window, cx: &mut Context<Self>) {
        if self.readonly || self.is_composing() {
            return;
        }
        if matches!(
            self.submit_policy,
            SubmitPolicy::Enter | SubmitPolicy::ModifiedEnter
        ) {
            cx.emit(BlockEditorEvent::SubmitRequested);
            return;
        }
        self.end_composition();
        if self.readonly || self.model.current_cell().is_none() {
            cx.propagate();
            return;
        }
        self.model.break_coalescing();
        self.edit(
            EditOrigin::Command("table_exit"),
            |m| m.exit_table().map(|_| ()),
            cx,
        );
        self.model.break_coalescing();
    }

    pub(crate) fn on_move_left(&mut self, _: &MoveLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.horizontal(false, false, cx);
    }
    pub(crate) fn on_move_right(&mut self, _: &MoveRight, _: &mut Window, cx: &mut Context<Self>) {
        self.horizontal(true, false, cx);
    }
    pub(crate) fn on_move_up(&mut self, _: &MoveUp, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(false, false, cx);
    }
    pub(crate) fn on_move_down(&mut self, _: &MoveDown, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(true, false, cx);
    }
    pub(crate) fn on_move_home(&mut self, _: &MoveHome, _: &mut Window, cx: &mut Context<Self>) {
        self.line_edge(false, false, cx);
    }
    pub(crate) fn on_move_end(&mut self, _: &MoveEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.line_edge(true, false, cx);
    }
    pub(crate) fn on_select_left(
        &mut self,
        _: &SelectLeft,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.horizontal(false, true, cx);
    }
    pub(crate) fn on_select_right(
        &mut self,
        _: &SelectRight,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.horizontal(true, true, cx);
    }
    pub(crate) fn on_select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(false, true, cx);
    }
    pub(crate) fn on_select_down(
        &mut self,
        _: &SelectDown,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.vertical(true, true, cx);
    }
    pub(crate) fn on_select_home(
        &mut self,
        _: &SelectHome,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.line_edge(false, true, cx);
    }
    pub(crate) fn on_select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.line_edge(true, true, cx);
    }
    pub(crate) fn on_move_doc_start(
        &mut self,
        _: &MoveDocStart,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.goal_x = None;
        self.move_to(self.model.doc.first_caret(), false, cx);
    }
    pub(crate) fn on_move_doc_end(
        &mut self,
        _: &MoveDocEnd,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.goal_x = None;
        self.move_to(self.model.doc.last_caret(), false, cx);
    }
    pub(crate) fn on_select_doc_start(
        &mut self,
        _: &SelectDocStart,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.goal_x = None;
        self.move_to(self.model.doc.first_caret(), true, cx);
    }
    pub(crate) fn on_select_doc_end(
        &mut self,
        _: &SelectDocEnd,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.goal_x = None;
        self.move_to(self.model.doc.last_caret(), true, cx);
    }
    pub(crate) fn on_select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.end_composition();
        let _ = self.model.run(EditorCommand::SelectAll);
        self.selection_changed(cx);
    }
    pub(crate) fn on_undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        self.end_composition();
        self.undo(cx);
    }
    pub(crate) fn on_redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        self.end_composition();
        self.redo(cx);
    }
    pub(crate) fn on_normal_text(
        &mut self,
        _: &NormalText,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.turn_into(EditorCommand::SetBlockKind(BlockKind::Paragraph), cx);
    }
    /// Runs a turn-into key's command on the caret's block or the selected blocks, as its own
    /// undo step.
    fn turn_into(&mut self, command: EditorCommand, cx: &mut Context<Self>) {
        if self.readonly {
            return;
        }
        self.end_composition();
        self.model.break_coalescing();
        let _ = self.run(command, cx);
        self.model.break_coalescing();
    }
    pub(crate) fn on_heading_1(&mut self, _: &Heading1, _: &mut Window, cx: &mut Context<Self>) {
        self.turn_into(
            EditorCommand::SetBlockKind(BlockKind::Heading { level: 1 }),
            cx,
        );
    }
    pub(crate) fn on_heading_2(&mut self, _: &Heading2, _: &mut Window, cx: &mut Context<Self>) {
        self.turn_into(
            EditorCommand::SetBlockKind(BlockKind::Heading { level: 2 }),
            cx,
        );
    }
    pub(crate) fn on_heading_3(&mut self, _: &Heading3, _: &mut Window, cx: &mut Context<Self>) {
        self.turn_into(
            EditorCommand::SetBlockKind(BlockKind::Heading { level: 3 }),
            cx,
        );
    }
    pub(crate) fn on_todo_list(&mut self, _: &TodoList, _: &mut Window, cx: &mut Context<Self>) {
        self.turn_into(EditorCommand::ToggleTask, cx);
    }
    pub(crate) fn on_bulleted_list(
        &mut self,
        _: &BulletedList,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.turn_into(EditorCommand::ToggleList { ordered: false }, cx);
    }
    pub(crate) fn on_numbered_list(
        &mut self,
        _: &NumberedList,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.turn_into(EditorCommand::ToggleList { ordered: true }, cx);
    }
    pub(crate) fn on_toggle_block(
        &mut self,
        _: &ToggleBlock,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.turn_into(EditorCommand::WrapInToggle, cx);
    }
    pub(crate) fn on_code_block(&mut self, _: &CodeBlock, _: &mut Window, cx: &mut Context<Self>) {
        self.turn_into(EditorCommand::SetCodeBlock { lang: None }, cx);
    }
    pub(crate) fn on_close_table_menu(
        &mut self,
        _: &CloseTableMenu,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_table_menu(cx);
    }
    fn table_key(&mut self, edit: Option<crate::TableEdit>, cx: &mut Context<Self>) {
        if self.readonly || self.model.current_cell().is_none() {
            cx.propagate();
            return;
        }
        self.end_composition();
        self.close_table_menu(cx);
        if let Some(edit) = edit {
            self.model.break_coalescing();
            let _ = self.run(EditorCommand::EditTable(edit), cx);
            self.model.break_coalescing();
        }
    }
    pub(crate) fn on_table_insert_column_left(
        &mut self,
        _: &TableInsertColumnLeft,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.table_key(Some(crate::TableEdit::AddColumnLeft), cx);
    }
    pub(crate) fn on_table_insert_column_right(
        &mut self,
        _: &TableInsertColumnRight,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.table_key(Some(crate::TableEdit::AddColumnRight), cx);
    }
    pub(crate) fn on_table_insert_row_above(
        &mut self,
        _: &TableInsertRowAbove,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.table_key(Some(crate::TableEdit::AddRowAbove), cx);
    }
    pub(crate) fn on_table_insert_row_below(
        &mut self,
        _: &TableInsertRowBelow,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.table_key(Some(crate::TableEdit::AddRowBelow), cx);
    }
    /// Cmd/Ctrl+Alt+Backspace: whole column(s) selected → delete them;
    /// otherwise delete the row(s) of the caret / cell selection, unless
    /// that includes the header row (then nothing happens).
    pub(crate) fn on_table_delete_line(
        &mut self,
        _: &TableDeleteLine,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edit = self.table_delete_edit();
        self.table_key(edit, cx);
    }
    /// What Cmd/Ctrl+Alt+Backspace does here (`None`: nothing).
    pub fn table_delete_edit(&self) -> Option<crate::TableEdit> {
        if self.model.whole_columns_selected() {
            return Some(crate::TableEdit::RemoveColumn);
        }
        let (_, rows, _) = self.model.table_span()?;
        (*rows.start() > 0).then_some(crate::TableEdit::RemoveRow)
    }
    pub(crate) fn on_toggle_bold(
        &mut self,
        _: &ToggleBold,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_mark(MarkKind::Bold, cx);
    }
    pub(crate) fn on_toggle_italic(
        &mut self,
        _: &ToggleItalic,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_mark(MarkKind::Italic, cx);
    }
    pub(crate) fn on_toggle_code(
        &mut self,
        _: &ToggleCode,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_mark(MarkKind::Code, cx);
    }
    pub(crate) fn on_toggle_underline(
        &mut self,
        _: &ToggleUnderline,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_mark(MarkKind::Underline, cx);
    }
    pub(crate) fn on_toggle_strikethrough(
        &mut self,
        _: &ToggleStrikethrough,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_mark(MarkKind::Strikethrough, cx);
    }
    pub(crate) fn on_indent(&mut self, _: &Indent, _: &mut Window, cx: &mut Context<Self>) {
        let _ = self.run(EditorCommand::Indent, cx);
    }
    pub(crate) fn on_outdent(&mut self, _: &Outdent, _: &mut Window, cx: &mut Context<Self>) {
        let _ = self.run(EditorCommand::Outdent, cx);
    }
    pub(crate) fn on_copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let (text, kind) = self.selected_text();
        if text.is_empty() {
            return;
        }
        cx.write_to_clipboard(match kind.tag() {
            Some(tag) => ClipboardItem::new_string_with_metadata(text, tag.to_string()),
            None => ClipboardItem::new_string(text),
        });
    }
    pub(crate) fn on_cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        self.end_composition();
        self.on_copy(&Copy, window, cx);
        self.edit(
            EditOrigin::Cut,
            |m| m.run(EditorCommand::DeleteSelection).map(|_| ()),
            cx,
        );
    }
    pub(crate) fn on_paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if self.readonly {
            return;
        }
        if let Some(item) = cx.read_from_clipboard() {
            self.paste(item, false, cx);
        }
    }
    pub(crate) fn on_duplicate(
        &mut self,
        _: &DuplicateBlocks,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = self.run(EditorCommand::DuplicateBlocks, cx);
    }
    pub(crate) fn on_paste_plain(
        &mut self,
        _: &PastePlain,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.readonly {
            return;
        }
        if let Some(item) = cx.read_from_clipboard() {
            self.paste(item, true, cx);
        }
    }

    /// Deliver semantic clipboard content. `plain` bypasses Markdown import.
    /// With Host policy this emits one request; there is no fallback insertion
    /// until the owner resolves it, so mixed image/text entries cannot double
    /// insert. This method itself never reads the system clipboard.
    pub fn paste(&mut self, item: ClipboardItem, plain: bool, cx: &mut Context<Self>) {
        if self.readonly {
            return;
        }
        self.end_composition();
        if self.clipboard_policy == ClipboardPolicy::Host {
            self.paste_sequence += 1;
            self.pending_paste = Some(self.paste_sequence);
            let request = PasteRequest {
                range: self.model.capture(self.model.selection.clone()),
                plain,
                copy: CopyKind::of(&item),
                sequence: self.paste_sequence,
            };
            cx.emit(BlockEditorEvent::PasteRequested { request, item });
        } else if let Some(text) = item.text() {
            self.paste_text(&text, plain, CopyKind::of(&item), cx);
        }
    }

    /// Pastes Markdown the app made from the clipboard (a web page's HTML, say), as the editor's
    /// own copies paste: parsed into blocks when it has more than one, else its inline marks and
    /// links go in at the caret, as one undo step.
    pub fn paste_markdown(&mut self, markdown: &str, cx: &mut Context<Self>) {
        if self.readonly {
            return;
        }
        self.end_composition();
        self.paste_text(markdown, false, CopyKind::Blocks, cx);
    }

    /// Resolve an intercepted paste with text not consumed by the host's other
    /// admissions (e.g. image attachments). `None` means wholly handled or
    /// rejected. Returns false when navigation/edits made the request stale.
    pub fn is_paste_current(&self, request: &PasteRequest) -> bool {
        !self.readonly
            && self.pending_paste == Some(request.sequence)
            && self.model.is_capture_current(&request.range)
    }
    pub fn apply_paste(
        &mut self,
        request: &PasteRequest,
        text: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.is_paste_current(request) {
            return false;
        }
        self.pending_paste = None;
        if let Some(text) = text {
            self.paste_text(text, request.plain, request.copy, cx);
        }
        true
    }
    /// Whether pasting `text` links the selection rather than replacing it, as Notion does: a
    /// web address alone (or `mailto:`), pasted over words selected in one line of text.
    pub fn pastes_as_link(&self, text: &str) -> bool {
        use super::kind::BlockKindData;
        let BlockSelection::Text { anchor, head } = self.model.selection() else {
            return false;
        };
        let url = text.trim();
        anchor != head
            && anchor.block == head.block
            && matches!(
                self.model.doc.kind(anchor.block),
                Some(
                    BlockKindData::Paragraph
                        | BlockKindData::Heading { .. }
                        | BlockKindData::TableCell
                )
            )
            && url.len() <= 2048
            && !url.chars().any(char::is_whitespace)
            && ["https://", "http://", "mailto:"].iter().any(|scheme| {
                url.len() > scheme.len() && url[..scheme.len()].eq_ignore_ascii_case(scheme)
            })
    }

    fn paste_text(&mut self, text: &str, plain: bool, copy: CopyKind, cx: &mut Context<Self>) {
        // A web address over selected words links them (⇧⌘V still pastes it as text).
        if !plain && self.pastes_as_link(text) {
            let url = text.trim().to_string();
            self.edit(
                EditOrigin::Paste,
                |model| {
                    model
                        .run(EditorCommand::ApplyMark(
                            super::marks::MarkChange::new().with_link(url, None),
                        ))
                        .map(|_| ())
                },
                cx,
            );
            return;
        }
        self.edit(
            EditOrigin::Paste,
            |model| {
                if !plain && copy == CopyKind::Blocks && model.paste_blocks_markdown(text)? {
                    return Ok(());
                }
                if !plain && copy != CopyKind::External && model.paste_inline_markdown(text)? {
                    return Ok(());
                }
                if !plain && model.paste_blocks(text)? {
                    return Ok(());
                }
                model.insert_text(text, EditOrigin::Paste)
            },
            cx,
        );
    }

    /// Markdown input rules (design §5.3): `# `..`###### `, `- `/`* `/`+ `
    /// and `1. ` at the start of a plain paragraph. The conversion is its own
    /// undo group after the typing, so one undo reverts it and keeps the
    /// typed text.
    fn apply_input_rule(&mut self, cx: &mut Context<Self>) {
        use super::kind::BlockKindData;
        let Some(caret) = self.model.caret() else {
            return;
        };
        let doc = &self.model.doc;
        if doc.kind(caret.block) != Some(&BlockKindData::Paragraph) {
            return;
        }
        // "```lang " typed into an otherwise empty paragraph.
        if self.rule_on(RuleKind::CodeFence)
            && let Some(lang) = doc
                .inline(caret.block)
                .and_then(|i| code_fence(i.text().strip_suffix(' ')?))
                .filter(|_| caret.offset == doc.leaf_len(caret.block).unwrap_or(0))
        {
            self.fence_to_code_block(caret.block, lang, cx);
            return;
        }
        let in_list = doc
            .parent(caret.block)
            .and_then(|parent| doc.kind(parent))
            .is_some_and(|kind| matches!(kind, BlockKindData::ListItem { .. }));
        let Some(text) = doc.inline(caret.block).map(|i| i.text().to_string()) else {
            return;
        };
        let prefix = &text[..caret.offset.min(text.len())];
        let Some(marker) = prefix.strip_suffix(' ') else {
            return;
        };
        let task = match marker {
            "[ ]" => Some(false),
            "[x]" | "[X]" => Some(true),
            _ => None,
        };
        let (commands, rule) = if self.rule_on(RuleKind::Heading)
            && !marker.is_empty()
            && marker.len() <= 6
            && marker.bytes().all(|b| b == b'#')
        {
            let level = marker.len() as u8;
            (
                vec![EditorCommand::SetBlockKind(BlockKind::Heading { level })],
                "heading",
            )
        } else if self.rule_on(RuleKind::BulletList)
            && !in_list
            && matches!(marker, "-" | "*" | "+")
        {
            (
                vec![EditorCommand::ToggleList { ordered: false }],
                "bullet_list",
            )
        } else if self.rule_on(RuleKind::OrderedList)
            && !in_list
            && marker.len() >= 2
            && marker.ends_with('.')
            && marker[..marker.len() - 1]
                .bytes()
                .all(|b| b.is_ascii_digit())
        {
            (
                vec![EditorCommand::ToggleList { ordered: true }],
                "ordered_list",
            )
        } else if self.rule_on(RuleKind::TaskItem)
            && let Some(checked) = task
        {
            let mut commands = Vec::new();
            if !in_list {
                commands.push(EditorCommand::ToggleList { ordered: false });
            }
            commands.push(EditorCommand::SetTaskChecked(checked));
            (commands, "task_item")
        } else if self.rule_on(RuleKind::Blockquote) && marker == ">" {
            (Vec::new(), "blockquote")
        } else {
            return;
        };
        let block = caret.block;
        let len = prefix.len();
        self.model.break_coalescing();
        self.model.history.begin_transaction();
        let _ = self.model.set_selection(BlockSelection::Text {
            anchor: BlockPosition::new(block, 0),
            head: BlockPosition::new(block, len),
        });
        let _ = self.model.delete(false);
        if commands.is_empty() {
            let _ = self.model.wrap_in_blockquote();
        }
        for command in commands {
            let _ = self.model.run(command);
        }
        self.model.history.commit_transaction();
        self.model.break_coalescing();
        self.after_edit(EditOrigin::InputRule(rule), cx);
    }

    /// Link input rule: `[text](url)` typed, on the closing `)`, becomes
    /// `text` with a link mark. One undo group: undo restores the source.
    fn apply_link_rule(&mut self, cx: &mut Context<Self>) {
        let Some(caret) = self.model.caret() else {
            return;
        };
        let Some(inline) = self.model.doc.inline(caret.block) else {
            return;
        };
        let Some((start, text, url)) = link_rule(inline.text(), caret.offset) else {
            return;
        };
        let block = caret.block;
        let pos = |offset| BlockPosition::new(block, offset);
        let text_end = start + 1 + text.len();
        self.model.break_coalescing();
        self.model.history.begin_transaction();
        // Drop "](url)" then "[".
        let _ = self.model.set_selection(BlockSelection::Text {
            anchor: pos(text_end),
            head: pos(caret.offset),
        });
        let _ = self.model.delete(false);
        let _ = self.model.set_selection(BlockSelection::Text {
            anchor: pos(start),
            head: pos(start + 1),
        });
        let _ = self.model.delete(false);
        let end = start + text.len();
        let _ = self.model.set_selection(BlockSelection::Text {
            anchor: pos(start),
            head: pos(end),
        });
        let _ = self.model.run(EditorCommand::ApplyMark(
            super::marks::MarkChange::new().with_link(url, None),
        ));
        let _ = self.model.set_selection(BlockSelection::caret(pos(end)));
        let after = super::marks::MarkChange::new()
            .clear(super::marks::MarkKind::Link)
            .apply(&self.model.active_marks().0);
        self.model.history.commit_transaction();
        self.model.break_coalescing();
        self.model.stored_marks = Some(after);
        self.after_edit(EditOrigin::InputRule("link"), cx);
    }

    /// Inline-mark input rules: a closing `` ` ``, `*`, `**` or `~~` typed
    /// after an opening one in the same leaf turns the text between into
    /// code, italic, bold or strikethrough and drops the delimiters. One undo
    /// group of its own: undo restores the literal delimiters.
    /// Typing shortcuts ([`super::InputRule::typography`]): what was just typed, at the caret,
    /// becomes its character, as its own undo step.
    fn apply_typography_rule(&mut self, cx: &mut Context<Self>) {
        use super::kind::BlockKindData;
        let Some(caret) = self.model.caret() else {
            return;
        };
        let doc = &self.model.doc;
        if !matches!(
            doc.kind(caret.block),
            Some(
                BlockKindData::Paragraph | BlockKindData::Heading { .. } | BlockKindData::TableCell
            )
        ) {
            return;
        }
        let Some(inline) = doc.inline(caret.block) else {
            return;
        };
        let text = inline.text();
        let Some(before) = text.get(..caret.offset) else {
            return;
        };
        let (len, with) = if before.ends_with("->") {
            (2, "→")
        } else if before.ends_with("<-") {
            (2, "←")
        } else if before.ends_with("-- ") {
            (3, "— ")
        } else {
            return;
        };
        let from = caret.offset - len;
        // Never in inline code or a link, nor in a web address being typed.
        let marked = inline.pieces().any(|(piece, marks, _)| {
            piece.start < caret.offset && piece.end > from && (marks.code || marks.link.is_some())
        });
        let word = before[..from]
            .rsplit(char::is_whitespace)
            .next()
            .unwrap_or_default();
        if marked || word.contains("://") || word.starts_with("www.") {
            return;
        }
        let block = caret.block;
        let pos = |offset| BlockPosition::new(block, offset);
        self.model.break_coalescing();
        self.model.history.begin_transaction();
        let _ = self.model.set_selection(BlockSelection::Text {
            anchor: pos(from),
            head: pos(caret.offset),
        });
        let _ = self
            .model
            .insert_text(with, EditOrigin::InputRule("typography"));
        self.model.history.commit_transaction();
        self.model.break_coalescing();
        self.after_edit(EditOrigin::InputRule("typography"), cx);
    }

    fn apply_mark_rule(&mut self, cx: &mut Context<Self>) {
        let Some(caret) = self.model.caret() else {
            return;
        };
        let Some(inline) = self.model.doc.inline(caret.block) else {
            return;
        };
        let Some((open, close, kind, typed_opening)) = mark_rule(inline, caret.offset) else {
            return;
        };
        let block = caret.block;
        let d = close.len();
        let pos = |offset| BlockPosition::new(block, offset);
        self.model.break_coalescing();
        self.model.history.begin_transaction();
        let _ = self.model.set_selection(BlockSelection::Text {
            anchor: pos(close.start),
            head: pos(close.end),
        });
        let _ = self.model.delete(false);
        let _ = self.model.set_selection(BlockSelection::Text {
            anchor: pos(open.start),
            head: pos(open.end),
        });
        let _ = self.model.delete(false);
        let end = close.start - d;
        let _ = self.model.set_selection(BlockSelection::Text {
            anchor: pos(open.start),
            head: pos(end),
        });
        let _ = self.model.run(EditorCommand::ApplyMark(
            super::marks::MarkChange::new().set(kind),
        ));
        // The caret stays where the user typed: after the span when the
        // closing delimiter came last, before it when the opening one did.
        let caret_at = if typed_opening { open.start } else { end };
        let _ = self
            .model
            .set_selection(BlockSelection::caret(pos(caret_at)));
        // Text typed next is outside the new span.
        let after = super::marks::MarkChange::new()
            .clear(kind)
            .apply(&self.model.active_marks().0);
        self.model.history.commit_transaction();
        self.model.break_coalescing();
        self.model.stored_marks = Some(after);
        self.after_edit(EditOrigin::InputRule("inline_mark"), cx);
    }

    /// Replace a typed code fence with an empty code block, caret inside,
    /// as its own undo group (one undo restores the typed fence).
    fn fence_to_code_block(&mut self, block: BlockId, lang: String, cx: &mut Context<Self>) {
        let len = self.model.doc.leaf_len(block).unwrap_or(0);
        self.model.break_coalescing();
        self.model.history.begin_transaction();
        let _ = self.model.set_selection(BlockSelection::Text {
            anchor: BlockPosition::new(block, 0),
            head: BlockPosition::new(block, len),
        });
        let _ = self.model.delete(false);
        let (lang, meta) = lang
            .split_once(char::is_whitespace)
            .map_or((lang.as_str(), None), |(lang, meta)| {
                (lang, Some(meta.trim_start().to_owned()))
            });
        let _ = self.model.set_code_block_info(Some(lang.to_owned()), meta);
        self.model.history.commit_transaction();
        self.model.break_coalescing();
        self.after_edit(EditOrigin::InputRule("code_block"), cx);
    }

    // ---- IME ---------------------------------------------------------------

    /// The IME sees the caret leaf as its document.
    fn ime_block(&self) -> Option<BlockId> {
        if let Some(m) = &self.marked {
            return Some(m.block);
        }
        let (_, head) = self.head_anchor()?;
        Some(head.block)
    }

    fn ime_text(&self) -> &str {
        self.ime_block()
            .and_then(|id| self.model.doc.leaf_text(id))
            .unwrap_or("")
    }

    fn select_utf16(&mut self, block: BlockId, range16: Range<usize>) {
        let text = self.ime_text();
        let range = utf16_to_byte(text, range16.start)..utf16_to_byte(text, range16.end);
        let _ = self.model.set_selection(BlockSelection::Text {
            anchor: BlockPosition::new(block, range.start),
            head: BlockPosition::new(block, range.end),
        });
    }

    fn select_marked_or(&mut self, range16: Option<Range<usize>>) {
        let Some(block) = self.ime_block() else {
            return;
        };
        if let Some(range16) = range16 {
            self.select_utf16(block, range16);
        } else if let Some(m) = self.marked.clone() {
            let _ = self.model.set_selection(BlockSelection::Text {
                anchor: BlockPosition::new(m.block, m.range.start),
                head: BlockPosition::new(m.block, m.range.end),
            });
        }
    }
}

fn command_name(command: &EditorCommand) -> &'static str {
    match command {
        EditorCommand::ToggleMark(_) => "toggle_mark",
        EditorCommand::ApplyMark(_) => "apply_mark",
        EditorCommand::SetBlockKind(_) => "set_block_kind",
        EditorCommand::ToggleList { .. } => "toggle_list",
        EditorCommand::ToggleTask => "toggle_task",
        EditorCommand::ToggleBlockquote => "toggle_blockquote",
        EditorCommand::SetCallout(_) => "set_callout",
        EditorCommand::SetCalloutLook { .. } => "set_callout_look",
        EditorCommand::WrapInToggle => "wrap_in_toggle",
        EditorCommand::SetToggleOpen { .. } => "set_toggle_open",
        EditorCommand::Unwrap => "unwrap",
        EditorCommand::InsertParagraphAfter(_) => "insert_paragraph",
        EditorCommand::InsertMarkdown(_) => "insert_markdown",
        EditorCommand::ReplaceBlock { .. } => "replace_block",
        EditorCommand::SetTaskChecked(_) => "set_task_checked",
        EditorCommand::Indent => "indent",
        EditorCommand::Outdent => "outdent",
        EditorCommand::MoveBlocks { .. } => "move_blocks",
        EditorCommand::DuplicateBlocks => "duplicate_blocks",
        EditorCommand::InsertBlock(_) => "insert_block",
        EditorCommand::SelectAll => "select_all",
        EditorCommand::DeleteSelection => "delete_selection",
        EditorCommand::SetCodeBlock { .. } => "code_block",
        EditorCommand::InsertColumns { .. } => "insert_columns",
        EditorCommand::SetColumnWidths { .. } => "set_column_widths",
        EditorCommand::InsertTable { .. } => "insert_table",
        EditorCommand::EditTable(_) => "edit_table",
    }
}

pub(crate) fn utf16_to_byte(text: &str, utf16: usize) -> usize {
    let mut count = 0;
    for (ix, ch) in text.char_indices() {
        if count >= utf16 {
            return ix;
        }
        count += ch.len_utf16();
    }
    text.len()
}

pub(crate) fn byte_to_utf16(text: &str, byte: usize) -> usize {
    text.get(..byte.min(text.len()))
        .map(|s| s.encode_utf16().count())
        .unwrap_or(0)
}

impl EntityInputHandler for BlockEditorState {
    /// A read-only document takes no typing, so the platform shows no keyboard for it.
    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        !self.readonly
    }

    fn text_for_range(
        &mut self,
        range16: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.ime_text();
        let range = utf16_to_byte(text, range16.start)..utf16_to_byte(text, range16.end);
        adjusted.replace(byte_to_utf16(text, range.start)..byte_to_utf16(text, range.end));
        text.get(range).map(str::to_string)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let (anchor, head) = self.head_anchor()?;
        let text = self.ime_text();
        // Cross-block selections are reported as the caret leaf's part.
        let in_leaf = |p: BlockPosition| {
            if p.block == head.block {
                p.offset
            } else if self.model.doc.cmp_positions(p, head).ok() == Some(std::cmp::Ordering::Less) {
                0
            } else {
                text.len()
            }
        };
        let (a, h) = (in_leaf(anchor), head.offset);
        Some(UTF16Selection {
            range: byte_to_utf16(text, a.min(h))..byte_to_utf16(text, a.max(h)),
            reversed: h < a,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let m = self.marked.as_ref()?;
        let text = self.model.doc.leaf_text(m.block)?;
        Some(byte_to_utf16(text, m.range.start)..byte_to_utf16(text, m.range.end))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.end_composition();
    }

    fn paste(&mut self, item: ClipboardItem, _: &mut Window, cx: &mut Context<Self>) {
        BlockEditorState::paste(self, item, false, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range16: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.readonly {
            return;
        }
        let composing = self.marked.is_some();
        self.select_marked_or(range16);
        let origin = if composing {
            EditOrigin::Ime
        } else {
            EditOrigin::Typing
        };
        self.edit(origin, |m| m.insert_text(text, origin), cx);
        self.end_composition();
        if text.ends_with(['>', '-', ' ']) && self.rule_on(RuleKind::Typography) {
            self.apply_typography_rule(cx);
        }
        if text == " " {
            self.apply_input_rule(cx);
        } else if text.ends_with(['`', '*', '~']) && self.rule_on(RuleKind::InlineMarks) {
            self.apply_mark_rule(cx);
        } else if text.ends_with(')') && self.rule_on(RuleKind::Link) {
            self.apply_link_rule(cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range16: Option<Range<usize>>,
        new_text: &str,
        new_selected16: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.readonly {
            return;
        }
        if new_text.is_empty() {
            // Cancelled composition: remove the marked text, close the group.
            if let Some(marked) = self.marked.clone() {
                self.select_marked_or(None);
                if !marked.range.is_empty() {
                    self.edit(EditOrigin::Ime, |m| m.delete(false), cx);
                }
            }
            self.end_composition();
            return;
        }
        self.select_marked_or(range16);
        let start = match self.model.doc.resolve_selection(self.model.selection()) {
            Ok(range) => range.start,
            Err(_) => return,
        };
        if !self.composition_open {
            // The whole composition is one undo step. Opened only once
            // something is about to be inserted; always closed by
            // `end_composition`.
            self.model.history.begin_transaction();
            self.composition_open = true;
        }
        let revision = self.model.revision();
        self.edit(
            EditOrigin::Ime,
            |m| m.insert_text(new_text, EditOrigin::Ime),
            cx,
        );
        let inserted = self.model.revision() != revision;
        let Some((_, head)) = self.head_anchor().filter(|_| inserted) else {
            // Nothing was inserted (e.g. into a code block): close the group.
            self.end_composition();
            return;
        };
        let block = head.block;
        let begin = if block == start.block {
            start.offset
        } else {
            head.offset.saturating_sub(new_text.len())
        };
        let range = begin..begin + new_text.len();
        self.marked = Some(Marked {
            block,
            range: range.clone(),
        });
        if let Some(sel16) = new_selected16 {
            let sel = utf16_to_byte(new_text, sel16.start)..utf16_to_byte(new_text, sel16.end);
            let _ = self.model.set_selection(BlockSelection::Text {
                anchor: BlockPosition::new(block, range.start + sel.start),
                head: BlockPosition::new(block, range.start + sel.end),
            });
        }
    }

    fn bounds_for_range(
        &mut self,
        range16: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let block = self.ime_block()?;
        let text = self.ime_text();
        let start = utf16_to_byte(text, range16.start);
        let end = utf16_to_byte(text, range16.end);
        let frame = self.frame.borrow();
        let width = self.style.caret_width();
        let a = frame.caret_bounds(BlockPosition::new(block, start), width)?;
        let b = frame.caret_bounds(BlockPosition::new(block, end), width)?;
        Some(Bounds::from_corners(
            a.origin,
            gpui::point(
                b.origin.x.max(a.origin.x + width),
                a.origin.y + a.size.height,
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let pos = self.frame.borrow().hit_test(at)?;
        if Some(pos.block) != self.ime_block() {
            return None;
        }
        Some(byte_to_utf16(self.ime_text(), pos.offset))
    }
}

/// The byte range of the contiguous run linking to `url` around `offset`.
fn link_extent(
    inline: &super::inline::InlineText,
    offset: usize,
    url: &SharedString,
) -> Option<Range<usize>> {
    let pieces: Vec<_> = inline
        .pieces()
        .map(|(range, marks, _)| (range, marks.link.as_ref().map(|l| l.url.clone())))
        .collect();
    let ix = pieces
        .iter()
        .position(|(r, _)| r.start <= offset && offset < r.end)?;
    let same = |i: usize| pieces[i].1.as_ref() == Some(url);
    let (mut lo, mut hi) = (ix, ix);
    while lo > 0 && same(lo - 1) {
        lo -= 1;
    }
    while hi + 1 < pieces.len() && same(hi + 1) {
        hi += 1;
    }
    Some(pieces[lo].0.start..pieces[hi].0.end)
}

/// `[text](url)` ending at `caret`: the `[` offset, the text and the url.
fn link_rule(text: &str, caret: usize) -> Option<(usize, String, String)> {
    let before = text.get(..caret)?.strip_suffix(')')?;
    let open_paren = before.rfind("](")?;
    let url = &before[open_paren + 2..];
    if url.is_empty() || url.contains(char::is_whitespace) {
        return None;
    }
    let head = &before[..open_paren];
    let open = head.rfind('[')?;
    let label = &head[open + 1..];
    if label.is_empty() || label.contains(['[', ']']) {
        return None;
    }
    Some((open, label.to_string(), url.to_string()))
}

/// The language of a typed code fence (```` ``` ```` plus an optional word).
fn code_fence(text: &str) -> Option<String> {
    let lang = text.strip_prefix("```")?;
    lang.chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '+' | '-' | '_' | '#' | '.'))
        .then(|| lang.to_string())
}

/// The `(opening delimiter, closing delimiter, mark, typed_opening)` of an
/// inline-mark input rule completed by the delimiter just typed before
/// `caret`. Either order works: the closing delimiter typed after the text
/// (`*it*`), or, when the text already ends with one, the opening delimiter
/// typed in front of it (`it*`, caret moved back, `*`). Nothing fires inside
/// inline code, across an atom, around empty / space-padded content, or for
/// an escaped (`\`) delimiter.
fn mark_rule(
    inline: &super::inline::InlineText,
    caret: usize,
) -> Option<(Range<usize>, Range<usize>, MarkKind, bool)> {
    let text = inline.text();
    let prefix = text.get(..caret)?;
    let (delim, kind) = typed_delimiter(prefix)?;
    let typed = caret - delim.len()..caret;
    let pair = closing_pair(text, typed.clone(), delim)
        .map(|open| (open, typed.clone(), false))
        .or_else(|| opening_pair(text, typed.clone(), delim).map(|close| (typed, close, true)))?;
    let (open, close, typed_opening) = pair;
    let content = &text[open.end..close.start];
    if content.is_empty()
        || content.contains(super::inline::ATOM_CHAR)
        || (kind != MarkKind::Code
            && (content.starts_with(char::is_whitespace) || content.ends_with(char::is_whitespace)))
    {
        return None;
    }
    let in_code = inline
        .pieces()
        .any(|(r, m, _)| m.code && r.start < close.end && r.end > open.start);
    (!in_code).then_some((open, close, kind, typed_opening))
}

/// The delimiter ending `prefix` and its mark (longest first).
fn typed_delimiter(prefix: &str) -> Option<(&'static str, MarkKind)> {
    if prefix.ends_with('`') {
        Some(("`", MarkKind::Code))
    } else if prefix.ends_with("~~") {
        Some(("~~", MarkKind::Strikethrough))
    } else if prefix.ends_with("**") {
        Some(("**", MarkKind::Bold))
    } else if prefix.ends_with('*') {
        Some(("*", MarkKind::Italic))
    } else {
        None
    }
}

/// Forward order: the opening `delim` before the just-typed closing one.
fn closing_pair(text: &str, close: Range<usize>, delim: &str) -> Option<Range<usize>> {
    let before = &text[..close.start];
    let start = before.rfind(delim)?;
    // `*` must not be half of a `**`.
    if delim == "*" && (before[..start].ends_with('*') || before.ends_with('*')) {
        return None;
    }
    Some(start..start + delim.len())
}

/// Reverse order: `delim` was just typed in front of text that already ends
/// with a matching closing `delim`. Both delimiters must sit on word edges
/// (so `2*3` or `snake_case*` style punctuation inside words stays literal),
/// neither may be escaped or half of a longer run of the same character, and
/// the closing one is the nearest after the caret.
fn opening_pair(text: &str, open: Range<usize>, delim: &str) -> Option<Range<usize>> {
    let ch = delim.chars().next()?;
    let before = &text[..open.start];
    let after = &text[open.end..];
    if before.ends_with(ch) || before.ends_with('\\') || after.starts_with(ch) {
        return None;
    }
    if before
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric)
    {
        return None;
    }
    let rel = after.find(delim)?;
    let close = open.end + rel..open.end + rel + delim.len();
    let (inner, tail) = (&text[open.end..close.start], &text[close.end..]);
    if inner.ends_with(ch) || inner.ends_with('\\') || tail.starts_with(ch) {
        return None;
    }
    if tail.chars().next().is_some_and(char::is_alphanumeric) {
        return None;
    }
    Some(close)
}

/// `block`'s highlights for `lang` and `code`: the cached ones while nothing changed, else
/// `highlighter`'s, kept for the next frame.
pub(crate) fn highlights(
    cache: &HighlightCache,
    highlighter: &CodeHighlightFn,
    block: BlockId,
    lang: &str,
    code: &str,
) -> Rc<[(Range<usize>, gpui::HighlightStyle)]> {
    if let Some(cached) = cache.borrow().get(&block)
        && Arc::ptr_eq(&cached.highlighter, highlighter)
        && cached.lang == lang
        && cached.code == code
    {
        return cached.styles.clone();
    }
    let styles: Rc<[_]> = highlighter(lang, code).into();
    cache.borrow_mut().insert(
        block,
        CachedHighlights {
            highlighter: highlighter.clone(),
            lang: lang.to_string(),
            code: code.to_string(),
            styles: styles.clone(),
        },
    );
    styles
}

/// Finding on the page.
struct Find {
    query: String,
    case_sensitive: bool,
    whole_word: bool,
    matches: Vec<super::FindMatch>,
    current: Option<usize>,
}

/// Whether `at` is in the room left of a line's first row (`line` tall, `width` wide), where a
/// to-do's box or a toggle's chevron is drawn. By touch it's a finger's target, 44 points each
/// way: wider into the margin and taller about the row, never into the text.
fn beside_first_line(
    at: Point<Pixels>,
    text: gpui::Bounds<Pixels>,
    line: Pixels,
    width: Pixels,
    touch: bool,
) -> bool {
    let (width, top, bottom) = if touch {
        let finger = gpui::px(44.);
        let middle = text.top() + line / 2.;
        (
            width.max(finger),
            middle - finger / 2.,
            middle + finger / 2.,
        )
    } else {
        (width, text.top(), text.top() + line)
    };
    at.y >= top && at.y < bottom && at.x < text.left() && at.x >= text.left() - width
}
