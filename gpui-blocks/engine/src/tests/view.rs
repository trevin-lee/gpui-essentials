// Changed in Trevin Lee's fork (2026): tests of callouts, toggles, host hooks and motion.
//! UI-slice tests: the entity, key bindings, frame seam, IME and perf
//! counters, driven through a real window in `TestAppContext`.

use gpui::{
    AppContext as _, Context, Entity, EntityInputHandler, InteractiveElement as _, IntoElement,
    Modifiers, MouseButton, ParentElement as _, Pixels, Render, StatefulInteractiveElement as _,
    Styled as _, TestAppContext, VisualTestContext, Window, div, px,
};

use crate::support::secondary_modifier;
use crate::{BlockEditor, BlockEditorState, BlockId, BlockKind, BlockPosition, BlockSelection};

struct Root(Entity<BlockEditorState>);

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(600.))
            .h(px(4000.))
            .child(BlockEditor::new(&self.0))
    }
}

const M: &str = if cfg!(target_os = "macos") {
    "cmd"
} else {
    "ctrl"
};

fn open<'a>(
    cx: &'a mut TestAppContext,
    source: &str,
) -> (Entity<BlockEditorState>, &'a mut VisualTestContext) {
    cx.update(crate::init_for_tests);
    let source = source.to_string();
    let (root, cx) = cx.add_window_view(move |window, cx| {
        Root(cx.new(|cx| BlockEditorState::new(window, cx).with_source(&source)))
    });
    let editor = root.read_with(cx, |root, _| root.0.clone());
    cx.update(|window, cx| {
        let focus = editor.read(cx).focus_handle.clone();
        window.focus(&focus, cx);
    });
    draw(cx);
    (editor, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
}

fn source(editor: &Entity<BlockEditorState>, cx: &VisualTestContext) -> String {
    editor.read_with(cx, |e, _| e.source())
}

fn caret_at(
    editor: &Entity<BlockEditorState>,
    cx: &mut VisualTestContext,
    leaf: usize,
    offset: usize,
) {
    editor.update(cx, |e, cx| {
        let id = e.model().document().leaves().nth(leaf).unwrap().id();
        e.set_selection(BlockSelection::caret(BlockPosition::new(id, offset)), cx)
            .unwrap();
    });
}

fn type_text(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_input(text);
    draw(cx);
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(&keys.replace("M-", &format!("{M}-")));
    draw(cx);
}

#[gpui::test]
fn typing_and_enter_build_paragraphs(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "");
    type_text(cx, "hello");
    keys(cx, "enter");
    type_text(cx, "world");
    assert_eq!(source(&editor, cx), "hello\n\nworld");
    keys(cx, "home backspace");
    assert_eq!(source(&editor, cx), "helloworld");
}

#[gpui::test]
fn mark_shortcuts_toggle_stored_and_range_marks(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "ab");
    caret_at(&editor, cx, 0, 2);
    keys(cx, "M-b");
    type_text(cx, "c");
    keys(cx, "M-b M-i");
    type_text(cx, "d");
    assert_eq!(source(&editor, cx), "ab**c***d*");
    // Range toggle: select "ab" and make it code.
    keys(cx, "home shift-right shift-right M-e");
    assert_eq!(source(&editor, cx), "`ab`**c***d*");
}

#[gpui::test]
fn arrows_cross_blocks_and_vertical_uses_frame(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "# Title\n\n- one\n- two\n\n1. first");
    caret_at(&editor, cx, 0, 5);
    keys(cx, "end right");
    let (leaf, offset) = editor.read_with(cx, |e, _| {
        let caret = e.model().caret().unwrap();
        let ix = e
            .model()
            .document()
            .leaves()
            .position(|l| l.id() == caret.block)
            .unwrap();
        (ix, caret.offset)
    });
    assert_eq!((leaf, offset), (1, 0));
    keys(cx, "down down");
    let kind = editor.read_with(cx, |e, _| e.model().document().leaves().count());
    assert_eq!(kind, 4);
    let at = editor.read_with(cx, |e, _| {
        let caret = e.model().caret().unwrap();
        e.model()
            .document()
            .leaves()
            .position(|l| l.id() == caret.block)
    });
    assert_eq!(at, Some(3), "down twice from `one` lands in `first`");
    keys(cx, "up");
    let at = editor.read_with(cx, |e, _| {
        let caret = e.model().caret().unwrap();
        e.model()
            .document()
            .leaves()
            .position(|l| l.id() == caret.block)
    });
    assert_eq!(at, Some(2));
}

#[gpui::test]
fn cross_block_selection_then_typing_joins(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "abc\n\ndef\n\nghi");
    caret_at(&editor, cx, 0, 1);
    keys(cx, "shift-down shift-right");
    let ranges = editor.read_with(cx, |e, _| e.selection_ranges().len());
    assert!(ranges >= 2, "selection spans blocks");
    type_text(cx, "X");
    let text = source(&editor, cx);
    assert!(text.starts_with("aX"), "{text}");
    assert!(text.ends_with("ghi"), "{text}");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "abc\n\ndef\n\nghi");
    keys(cx, "M-shift-z");
    assert_eq!(source(&editor, cx), text);
}

#[gpui::test]
fn typing_coalesces_and_undo_redo(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "");
    type_text(cx, "abc");
    keys(cx, "left");
    type_text(cx, "X");
    assert_eq!(source(&editor, cx), "abXc");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "abc");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "");
    keys(cx, "M-shift-z M-shift-z");
    assert_eq!(source(&editor, cx), "abXc");
}

#[gpui::test]
fn ime_composition_is_one_undo_step(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "a");
    caret_at(&editor, cx, 0, 1);
    cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.replace_and_mark_text_in_range(None, "n", None, window, cx);
            e.replace_and_mark_text_in_range(None, "ni", None, window, cx);
            assert_eq!(e.marked_text_range(window, cx), Some(1..3));
            e.replace_text_in_range(None, "你", window, cx);
            assert_eq!(e.marked_text_range(window, cx), None);
        })
    });
    draw(cx);
    assert_eq!(source(&editor, cx), "a你");
    let utf16 =
        cx.update(|window, cx| editor.update(cx, |e, cx| e.selected_text_range(false, window, cx)));
    assert_eq!(utf16.map(|s| s.range), Some(2..2));
    let bounds = cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.bounds_for_range(0..1, Default::default(), window, cx)
        })
    });
    assert!(bounds.is_some());
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "a");
}

#[gpui::test]
fn list_and_heading_commands(cx: &mut TestAppContext) {
    use crate::EditorCommand;
    let (editor, cx) = open(cx, "one\n\ntwo");
    editor.update(cx, |e, cx| {
        e.run(EditorCommand::ToggleList { ordered: false }, cx)
            .unwrap();
    });
    draw(cx);
    assert_eq!(source(&editor, cx), "- one\n\ntwo");
    caret_at(&editor, cx, 1, 0);
    editor.update(cx, |e, cx| {
        e.run(
            EditorCommand::SetBlockKind(BlockKind::Heading { level: 2 }),
            cx,
        )
        .unwrap();
    });
    draw(cx);
    assert_eq!(source(&editor, cx), "- one\n\n## two");
    // The list leaf is indented in the frame; the heading is not.
    editor.read_with(cx, |e, _| {
        let frame = e.frame.borrow();
        assert!(frame.leaves[0].bounds().left() > frame.leaves[1].bounds().left());
        assert!(frame.leaves[1].line_height() > frame.leaves[0].line_height());
    });
}

#[gpui::test]
fn mouse_click_and_drag_select(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "first block\n\nsecond block");
    let (a, b) = editor.read_with(cx, |e, _| {
        let f = e.frame.borrow();
        let l0 = &f.leaves[0];
        let l1 = &f.leaves[1];
        (
            l0.bounds().origin + gpui::point(px(1.), l0.line_height() / 2.),
            l1.bounds().origin + gpui::point(px(1000.), l1.line_height() / 2.),
        )
    });
    cx.simulate_mouse_down(a, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(b, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(b, MouseButton::Left, Modifiers::none());
    draw(cx);
    type_text(cx, "Z");
    assert_eq!(source(&editor, cx), "Z");
}

/// Perf (D9): steady frames rebuild nothing; a keystroke re-projects one
/// leaf, even in a long document.
#[gpui::test]
fn long_document_reprojects_one_leaf_per_keystroke(cx: &mut TestAppContext) {
    let mut doc = String::new();
    for i in 0..1200 {
        match i % 4 {
            0 => doc.push_str(&format!("## Heading {i}\n\n")),
            1 => doc.push_str(&format!("- item {i} with **bold** and `code`\n\n")),
            2 => doc.push_str(&format!("1. ordered {i}\n\n")),
            _ => doc.push_str(&format!(
                "Paragraph {i} with *italic* text that wraps a little.\n\n"
            )),
        }
    }
    let (editor, cx) = open(cx, &doc);
    let leaves = editor.read_with(cx, |e, _| e.model().document().leaves().count());
    assert!(leaves >= 1000, "{leaves}");
    let before = editor.read_with(cx, |e, _| e.snapshots.rebuilds);
    draw(cx);
    let frame = std::time::Instant::now();
    cx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    let frame = frame.elapsed();
    let steady = editor.read_with(cx, |e, _| e.snapshots.rebuilds);
    assert_eq!(before, steady, "steady frames rebuild nothing");
    caret_at(&editor, cx, 500, 0);
    let t = std::time::Instant::now();
    type_text(cx, "x");
    let elapsed = t.elapsed();
    let after = editor.read_with(cx, |e, _| e.snapshots.rebuilds);
    assert_eq!(after - steady, 1, "one snapshot per edit");
    eprintln!(
        "perf: {leaves} leaves, full frame {frame:?}, keystroke+frame {elapsed:?} ({} build, test platform)",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );
}

fn events(
    editor: &Entity<BlockEditorState>,
    cx: &mut VisualTestContext,
) -> std::rc::Rc<std::cell::RefCell<usize>> {
    let count = std::rc::Rc::new(std::cell::RefCell::new(0));
    let c = count.clone();
    cx.update(|_, cx| {
        cx.subscribe(editor, move |_, event: &crate::BlockEditorEvent, _| {
            if matches!(event, crate::BlockEditorEvent::Changed { .. }) {
                *c.borrow_mut() += 1;
            }
        })
        .detach();
    });
    count
}

/// Review P1: an empty composition must not leave an undo group open.
#[gpui::test]
fn empty_ime_mark_does_not_leak_undo_group(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "a");
    caret_at(&editor, cx, 0, 1);
    cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.replace_and_mark_text_in_range(None, "", None, window, cx);
            assert!(!e.composition_open());
        })
    });
    type_text(cx, "b");
    keys(cx, "enter");
    type_text(cx, "c");
    assert_eq!(source(&editor, cx), "ab\n\nc");
    keys(cx, "M-z");
    assert_ne!(
        source(&editor, cx),
        "ab\n\nc",
        "undo works after an empty mark"
    );
}

#[gpui::test]
fn cancelled_ime_restores_text_and_closes_group(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "ab");
    caret_at(&editor, cx, 0, 2);
    cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.replace_and_mark_text_in_range(None, "n", None, window, cx);
            e.replace_and_mark_text_in_range(None, "ni", None, window, cx);
            e.replace_and_mark_text_in_range(None, "", None, window, cx);
            assert!(!e.composition_open());
            assert_eq!(e.marked_text_range(window, cx), None);
        })
    });
    draw(cx);
    assert_eq!(source(&editor, cx), "ab");
    type_text(cx, "c");
    assert_eq!(source(&editor, cx), "abc");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "ab");
}

#[gpui::test]
fn ime_over_cross_block_selection(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "abc\n\ndef");
    editor.update(cx, |e, cx| {
        let ids: Vec<_> = e.model().document().leaves().map(|l| l.id()).collect();
        e.set_selection(
            BlockSelection::Text {
                anchor: BlockPosition::new(ids[0], 1),
                head: BlockPosition::new(ids[1], 2),
            },
            cx,
        )
        .unwrap();
    });
    cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.replace_and_mark_text_in_range(None, "x", None, window, cx);
            assert_eq!(e.marked_text_range(window, cx), Some(1..2));
            e.replace_text_in_range(None, "X", window, cx);
            assert!(!e.composition_open());
        })
    });
    draw(cx);
    assert_eq!(source(&editor, cx), "aXf");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "abc\n\ndef");
}

fn caret_text_and_kind(
    editor: &Entity<BlockEditorState>,
    cx: &VisualTestContext,
) -> (String, Option<BlockKind>) {
    editor.read_with(cx, |e, _| {
        let c = e.model().caret().unwrap();
        let leaf = e.model().document().block(c.block).unwrap();
        (
            leaf.text().unwrap_or("").to_string(),
            e.block_kind_at_caret(),
        )
    })
}

#[gpui::test]
fn input_rules_make_headings_and_lists(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "");
    type_text(cx, "## ");
    type_text(cx, "Title");
    keys(cx, "enter");
    type_text(cx, "- ");
    type_text(cx, "item");
    assert_eq!(source(&editor, cx), "## Title\n\n- item");
}

#[gpui::test]
fn ordered_list_input_rule(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "");
    type_text(cx, "1. ");
    type_text(cx, "first");
    assert_eq!(source(&editor, cx), "1. first");
}

#[gpui::test]
fn undo_reverts_input_rule_but_keeps_typed_marker(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "");
    type_text(cx, "# ");
    assert_eq!(
        caret_text_and_kind(&editor, cx),
        (String::new(), Some(BlockKind::Heading { level: 1 }))
    );
    keys(cx, "M-z");
    assert_eq!(
        caret_text_and_kind(&editor, cx),
        ("# ".to_string(), Some(BlockKind::Paragraph))
    );
}

#[gpui::test]
fn no_change_event_on_noop_command(cx: &mut TestAppContext) {
    use crate::EditorCommand;
    let (editor, cx) = open(cx, "plain");
    let count = events(&editor, cx);
    editor.update(cx, |e, cx| {
        let _ = e.run(EditorCommand::Outdent, cx);
    });
    assert_eq!(*count.borrow(), 0);
    editor.update(cx, |e, cx| {
        e.run(EditorCommand::ToggleList { ordered: false }, cx)
            .unwrap();
    });
    assert_eq!(*count.borrow(), 1);
}

#[gpui::test]
fn ctrl_home_and_end_jump_to_the_document_edges(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "one\n\ntwo\n\nthree");
    caret_at(&editor, cx, 1, 1);
    keys(cx, "M-end");
    let caret = |editor: &Entity<BlockEditorState>, cx: &mut VisualTestContext| {
        editor.read_with(cx, |e, _| {
            let c = e.model().caret().unwrap();
            let ix = e
                .model()
                .document()
                .leaves()
                .position(|l| l.id() == c.block);
            (ix, c.offset)
        })
    };
    assert_eq!(caret(&editor, cx), (Some(2), 5));
    keys(cx, "M-home");
    assert_eq!(caret(&editor, cx), (Some(0), 0));
    keys(cx, "M-shift-end");
    editor.read_with(cx, |e, _| {
        assert!(
            matches!(e.selection(), BlockSelection::Text { anchor, head } if anchor != head),
            "extends to the end"
        );
    });
    type_text(cx, "X");
    assert_eq!(source(&editor, cx), "X");
}

#[gpui::test]
fn escape_selects_the_block_and_arrows_move_the_selection(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "one\n\n- a\n- b\n\nthree");
    let top: Vec<BlockId> = editor.read_with(cx, |e, _| {
        e.model()
            .document()
            .root()
            .children()
            .map(|b| b.id())
            .collect()
    });
    let items: Vec<BlockId> = editor.read_with(cx, |e, _| {
        e.model()
            .document()
            .block(top[1])
            .unwrap()
            .children()
            .map(|b| b.id())
            .collect()
    });
    let selected = |cx: &mut VisualTestContext| editor.read_with(cx, |e, _| e.selection().clone());
    caret_at(&editor, cx, 0, 1);
    keys(cx, "escape");
    assert_eq!(
        selected(cx),
        BlockSelection::Blocks {
            anchor: top[0],
            head: top[0]
        }
    );
    keys(cx, "down");
    assert_eq!(
        selected(cx),
        BlockSelection::Blocks {
            anchor: top[1],
            head: top[1]
        }
    );
    keys(cx, "shift-down");
    assert_eq!(
        selected(cx),
        BlockSelection::Blocks {
            anchor: top[1],
            head: top[2]
        }
    );
    keys(cx, "down");
    assert_eq!(
        selected(cx),
        BlockSelection::Blocks {
            anchor: top[2],
            head: top[2]
        },
        "stays at the last"
    );
    keys(cx, "up");
    keys(cx, "up");
    assert_eq!(
        selected(cx),
        BlockSelection::Blocks {
            anchor: top[0],
            head: top[0]
        }
    );
    // Enter: back into the text, at the block's end.
    keys(cx, "enter");
    assert_eq!(
        selected(cx),
        BlockSelection::caret(BlockPosition::new(
            editor.read_with(cx, |e, _| e
                .model()
                .document()
                .leaves()
                .next()
                .unwrap()
                .id()),
            3
        ))
    );
    assert_eq!(
        source(&editor, cx),
        "one\n\n- a\n- b\n\nthree",
        "nothing typed"
    );
    // In a list, Esc selects the item, and the arrows step through the items.
    caret_at(&editor, cx, 1, 0);
    keys(cx, "escape");
    assert_eq!(
        selected(cx),
        BlockSelection::Blocks {
            anchor: items[0],
            head: items[0]
        }
    );
    keys(cx, "down");
    assert_eq!(
        selected(cx),
        BlockSelection::Blocks {
            anchor: items[1],
            head: items[1]
        }
    );
    // With blocks selected, a second Esc is the app's: the selection stays.
    keys(cx, "escape");
    assert_eq!(
        selected(cx),
        BlockSelection::Blocks {
            anchor: items[1],
            head: items[1]
        }
    );
}

#[gpui::test]
fn arrows_collapse_whole_block_selection(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "one\n\ntwo\n\nthree");
    editor.update(cx, |e, cx| {
        let ids: Vec<_> = e
            .model()
            .document()
            .root()
            .children()
            .map(|b| b.id())
            .collect();
        e.set_selection(
            BlockSelection::Blocks {
                anchor: ids[0],
                head: ids[1],
            },
            cx,
        )
        .unwrap();
    });
    keys(cx, "right");
    let caret = editor.read_with(cx, |e, _| {
        let c = e.model().caret().unwrap();
        let ix = e
            .model()
            .document()
            .leaves()
            .position(|l| l.id() == c.block);
        (ix, c.offset)
    });
    assert_eq!(caret, (Some(1), 3));
}

#[gpui::test]
fn backspace_and_delete_join_blocks(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "ab\n\ncd\n\nef");
    caret_at(&editor, cx, 1, 0);
    keys(cx, "backspace");
    assert_eq!(source(&editor, cx), "abcd\n\nef");
    keys(cx, "end delete");
    assert_eq!(source(&editor, cx), "abcdef");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "abcd\n\nef");
}

#[gpui::test]
fn paste_multiline_splits_blocks(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "ab");
    caret_at(&editor, cx, 0, 1);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("X\nY".into()));
    keys(cx, "M-v");
    assert_eq!(source(&editor, cx), "aX\n\nYb");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "ab");
}

#[gpui::test]
fn a_web_address_pasted_over_words_links_them(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "read the plan today");
    select_in(&editor, cx, (0, 9), (0, 13));
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
        " https://example.com/plan \n".into(),
    ));
    keys(cx, "M-v");
    assert_eq!(
        source(&editor, cx),
        "read the [plan](https://example.com/plan) today"
    );
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "read the plan today", "one undo step");
    // Plain paste, a caret, more than an address, or not an address: pasted as text.
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
        "https://example.com/plan".into(),
    ));
    select_in(&editor, cx, (0, 9), (0, 13));
    keys(cx, "M-shift-v");
    assert_eq!(
        source(&editor, cx),
        "read the https://example.com/plan today"
    );
    keys(cx, "M-z");
    caret_at(&editor, cx, 0, 4);
    keys(cx, "M-v");
    assert!(
        source(&editor, cx).starts_with("readhttps://example.com/plan"),
        "{}",
        source(&editor, cx)
    );
    keys(cx, "M-z");
    for text in [
        "see https://example.com",
        "example.com",
        "javascript:alert(1)",
    ] {
        select_in(&editor, cx, (0, 9), (0, 13));
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.into()));
        keys(cx, "M-v");
        assert!(
            !source(&editor, cx).contains("]("),
            "{text}: {}",
            source(&editor, cx)
        );
        keys(cx, "M-z");
    }
}

#[gpui::test]
fn readonly_blocks_edits_but_not_navigation(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "ab\n\ncd");
    editor.update(cx, |e, cx| e.set_readonly(true, cx));
    caret_at(&editor, cx, 0, 2);
    type_text(cx, "x");
    keys(cx, "backspace enter M-b");
    cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.replace_and_mark_text_in_range(None, "n", None, window, cx)
        })
    });
    assert_eq!(source(&editor, cx), "ab\n\ncd");
    keys(cx, "right");
    let ix = editor.read_with(cx, |e, _| {
        let c = e.model().caret().unwrap();
        e.model()
            .document()
            .leaves()
            .position(|l| l.id() == c.block)
    });
    assert_eq!(ix, Some(1));
}

const TABLE_DOC: &str = "a\n\n| x | y |\n| --- | --- |\n| 1 | 2 |\n\nb";

/// Window point of `offset` in the `ix`-th document leaf (cells included).
fn leaf_point(
    editor: &Entity<BlockEditorState>,
    cx: &mut VisualTestContext,
    ix: usize,
    offset: usize,
) -> gpui::Point<gpui::Pixels> {
    draw(cx);
    editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().nth(ix).unwrap().id();
        let b = e
            .frame
            .borrow()
            .caret_bounds(BlockPosition::new(id, offset), px(1.))
            .expect("leaf laid out");
        gpui::point(b.origin.x + px(1.), b.center().y)
    })
}

#[gpui::test]
fn table_cells_click_type_tab_and_cell_selection(cx: &mut TestAppContext) {
    // Leaves: a, x, y, 1, 2, b.
    let (editor, cx) = open(cx, TABLE_DOC);
    let original = source(&editor, cx);
    // Click in cell "1": a caret, not a node selection.
    let at = leaf_point(&editor, cx, 3, 1);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(caret_leaf(&editor, cx), Some(3));
    type_text(cx, "0");
    keys(cx, "M-b");
    type_text(cx, "B");
    assert!(
        source(&editor, cx).contains("| 10**B** | 2 |"),
        "{}",
        source(&editor, cx)
    );
    // Arrows cross cell boundaries: right into "2", up into "y", down back.
    keys(cx, "right");
    assert_eq!(caret_leaf(&editor, cx), Some(4));
    keys(cx, "up");
    assert_eq!(caret_leaf(&editor, cx), Some(2));
    keys(cx, "down");
    assert_eq!(caret_leaf(&editor, cx), Some(4));
    // Shift+Tab / Tab move between cells; Tab in the last cell adds a row.
    keys(cx, "shift-tab");
    assert_eq!(caret_leaf(&editor, cx), Some(3));
    keys(cx, "tab tab");
    let s = source(&editor, cx);
    assert!(s.contains("| 10**B** | 2 |\n|  |  |"), "{s}");
    type_text(cx, "n");
    assert!(source(&editor, cx).contains("| n |  |"));
    keys(cx, "M-z M-z M-z M-z M-z");
    assert_eq!(source(&editor, cx), original);
    // Drag from "x" to "2": a cell selection; copy gives a table.
    let from = leaf_point(&editor, cx, 1, 0);
    let to = leaf_point(&editor, cx, 4, 1);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    assert!(editor.read_with(cx, |e, _| matches!(
        e.model().selection(),
        BlockSelection::Cells { .. }
    )));
    assert_eq!(editor.update(cx, |e, _| e.selection_ranges().len()), 4);
    keys(cx, "M-c");
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert_eq!(copied, "| x | y |\n| --- | --- |\n| 1 | 2 |");
    // Delete clears contents and keeps the table.
    keys(cx, "backspace");
    assert_eq!(
        source(&editor, cx),
        "a\n\n|  |  |\n| --- | --- |\n|  |  |\n\nb"
    );
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), original);
}

#[gpui::test]
fn backspace_after_table_selects_it_and_copy_round_trips(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, TABLE_DOC);
    let original = source(&editor, cx);
    let last = editor.read_with(cx, |e, _| e.model().document().leaves().count() - 1);
    caret_at(&editor, cx, last, 0);
    keys(cx, "backspace");
    assert_eq!(
        source(&editor, cx),
        original,
        "first Backspace only selects"
    );
    keys(cx, "M-c");
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert!(copied.starts_with("| x | y |"), "{copied:?}");
    assert!(original.contains(&copied));
    keys(cx, "M-x");
    assert_eq!(source(&editor, cx), "a\n\nb");
}

/// An edit inside a 1000-item list rebuilds the view's snapshot once.
#[gpui::test]
fn edit_inside_big_list_rebuilds_the_snapshot_once(cx: &mut TestAppContext) {
    let doc: String = (0..1000).map(|i| format!("- item {i}\n")).collect();
    let (editor, cx) = open(cx, &doc);
    draw(cx);
    let frame = std::time::Instant::now();
    cx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
    });
    let frame = frame.elapsed();
    let steady = editor.read_with(cx, |e, _| e.snapshots.rebuilds);
    caret_at(&editor, cx, 500, 0);
    let t = std::time::Instant::now();
    type_text(cx, "x");
    let elapsed = t.elapsed();
    let after = editor.read_with(cx, |e, _| e.snapshots.rebuilds);
    assert_eq!(after - steady, 1, "one snapshot per edit");
    assert!(source(&editor, cx).contains("- xitem 500\n"));
    eprintln!(
        "perf: 1000-item list, full frame {frame:?}, keystroke+frame {elapsed:?} ({} build, test platform)",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );
}

fn caret_leaf(editor: &Entity<BlockEditorState>, cx: &VisualTestContext) -> Option<usize> {
    editor.read_with(cx, |e, _| {
        let c = e.model().caret()?;
        e.model()
            .document()
            .leaves()
            .position(|l| l.id() == c.block)
    })
}

/// Culling (light virtualization): only blocks near the viewport are laid
/// out, and up/down still walks every block, including culled ones.
#[gpui::test]
fn culled_blocks_are_navigable(cx: &mut TestAppContext) {
    let doc: String = (0..600).map(|i| format!("paragraph {i}\n\n")).collect();
    let doc = doc.trim_end().to_string();
    let (editor, cx) = open(cx, &doc);
    draw(cx);
    draw(cx);
    let rendered = editor.read_with(cx, |e, _| e.cull.borrow().rendered);
    assert!(rendered < 200, "laid out {rendered} of 600");
    caret_at(&editor, cx, 0, 0);
    for _ in 0..450 {
        keys(cx, "down");
    }
    assert_eq!(caret_leaf(&editor, cx), Some(450));
    draw(cx);
    // The caret's block is laid out and has geometry.
    assert!(editor.read_with(cx, |e, _| {
        let c = e.model().caret().unwrap();
        e.frame.borrow().leaf(c.block).is_some()
    }));
    for _ in 0..450 {
        keys(cx, "up");
    }
    assert_eq!(caret_leaf(&editor, cx), Some(0));
    // Typing far down edits the right block.
    caret_at(&editor, cx, 599, 0);
    type_text(cx, "x");
    assert!(source(&editor, cx).ends_with("xparagraph 599"));
}

/// A long top-level list is culled in chunks; up/down crosses culled items
/// and ordered numbering continues across chunks.
#[gpui::test]
fn long_list_is_culled_in_chunks_and_navigable(cx: &mut TestAppContext) {
    let doc: String = (0..1000)
        .map(|i| format!("{}. item {i}\n", i + 1))
        .collect();
    let (editor, cx) = open(cx, &doc);
    draw(cx);
    draw(cx);
    let rendered = editor.read_with(cx, |e, _| e.cull.borrow().rendered);
    assert!(rendered < 10, "laid out {rendered} chunks of ~32");
    caret_at(&editor, cx, 0, 0);
    for _ in 0..300 {
        keys(cx, "down");
    }
    assert_eq!(caret_leaf(&editor, cx), Some(300));
    type_text(cx, "x");
    assert!(source(&editor, cx).contains("301. xitem 300\n"));
}

struct Scrolled(Entity<BlockEditorState>, gpui::ScrollHandle);

impl Render for Scrolled {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("scroll")
            .w(px(600.))
            .h(px(300.))
            .overflow_y_scroll()
            .track_scroll(&self.1)
            .child(BlockEditor::new(&self.0))
    }
}

/// The first frame lays out only the blocks around where the editor is shown, not every block
/// of a long document: most of the time it took to open one.
#[gpui::test]
fn the_first_frame_lays_out_only_what_is_shown(cx: &mut TestAppContext) {
    cx.update(crate::init_for_tests);
    let doc: String = (0..2000).map(|i| format!("paragraph {i}\n\n")).collect();
    let handle = gpui::ScrollHandle::new();
    let scroll = handle.clone();
    let (root, cx) = cx.add_window_view(move |window, cx| {
        let editor = cx.new(|cx| {
            let mut state = BlockEditorState::new(window, cx).with_source(&doc);
            state.set_scroll_handle(scroll.clone());
            state
        });
        Scrolled(editor, scroll)
    });
    let editor = root.read_with(cx, |root, _| root.0.clone());
    // Opening the window drew its first frame.
    let rendered = editor.read_with(cx, |e, _| e.cull.borrow().rendered);
    assert!(
        (1..300).contains(&rendered),
        "laid out {rendered} of 2000 in the first frame"
    );
    let _ = handle;
}

/// With a scroll handle, moving the caret into a culled block scrolls it
/// into view once the block is laid out.
#[gpui::test]
fn caret_is_scrolled_into_view(cx: &mut TestAppContext) {
    cx.update(crate::init_for_tests);
    let doc: String = (0..400).map(|i| format!("paragraph {i}\n\n")).collect();
    let handle = gpui::ScrollHandle::new();
    let scroll = handle.clone();
    let (root, cx) = cx.add_window_view(move |window, cx| {
        let editor = cx.new(|cx| {
            let mut state = BlockEditorState::new(window, cx).with_source(&doc);
            state.set_scroll_handle(scroll.clone());
            state
        });
        Scrolled(editor, scroll)
    });
    let editor = root.read_with(cx, |root, _| root.0.clone());
    cx.update(|window, cx| {
        let focus = editor.read(cx).focus_handle.clone();
        window.focus(&focus, cx);
    });
    draw(cx);
    draw(cx);
    let rendered = editor.read_with(cx, |e, _| e.cull.borrow().rendered);
    assert!(rendered < 100, "laid out {rendered} of 400");
    caret_at(&editor, cx, 0, 0);
    for _ in 0..200 {
        keys(cx, "down");
    }
    for _ in 0..4 {
        draw(cx);
    }
    assert_eq!(caret_leaf(&editor, cx), Some(200));
    let (caret, view) = editor.read_with(cx, |e, _| {
        let c = e.model().caret().unwrap();
        (e.frame.borrow().caret_bounds(c, px(1.)), handle.bounds())
    });
    let caret = caret.expect("caret block laid out");
    assert!(
        caret.top() >= view.top() - px(1.) && caret.bottom() <= view.bottom() + px(1.),
        "caret {caret:?} outside view {view:?}"
    );
    assert!(handle.offset().y < px(0.));
}

/// Phase 5 culling: blocks scrolled away aren't laid out, and scrolling
/// back rebuilds no snapshot.
#[gpui::test]
fn scrolled_back_blocks_rebuild_no_snapshot(cx: &mut TestAppContext) {
    cx.update(crate::init_for_tests);
    let doc: String = (0..400).map(|i| format!("paragraph {i}\n\n")).collect();
    let handle = gpui::ScrollHandle::new();
    let scroll = handle.clone();
    let (root, cx) = cx.add_window_view(move |window, cx| {
        let editor = cx.new(|cx| {
            let mut state = BlockEditorState::new(window, cx).with_source(&doc);
            state.set_scroll_handle(scroll.clone());
            state
        });
        Scrolled(editor, scroll)
    });
    let editor = root.read_with(cx, |root, _| root.0.clone());
    for _ in 0..3 {
        draw(cx);
    }
    let built = editor.read_with(cx, |e, _| e.snapshots.rebuilds);
    // Scroll far down (the top blocks get culled), then back to the top.
    handle.set_offset(gpui::point(px(0.), px(-6000.)));
    for _ in 0..3 {
        draw(cx);
    }
    let culled_top = editor.read_with(cx, |e, _| {
        // Block 1 (block 0 holds the caret and stays pinned).
        let second = e.model().document().leaves().nth(1).unwrap().id();
        e.frame.borrow().leaf(second).is_none()
    });
    assert!(culled_top, "the top blocks are culled while scrolled away");
    handle.set_offset(gpui::point(px(0.), px(0.)));
    draw(cx);
    assert_eq!(
        editor.read_with(cx, |e, _| e.snapshots.rebuilds),
        built,
        "no snapshot rebuilt"
    );
}

#[gpui::test]
fn copied_table_pastes_back_as_a_table(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, TABLE_DOC);
    let original = source(&editor, cx);
    let last = editor.read_with(cx, |e, _| e.model().document().leaves().count() - 1);
    caret_at(&editor, cx, last, 0);
    keys(cx, "backspace");
    keys(cx, "M-x");
    assert_eq!(source(&editor, cx), "a\n\nb");
    keys(cx, "M-v");
    assert_eq!(source(&editor, cx), original, "cut + paste round-trips");
    // Pasting again at the end of "b" appends a second copy.
    let last = editor.read_with(cx, |e, _| e.model().document().leaves().count() - 1);
    caret_at(&editor, cx, last, 1);
    keys(cx, "M-v");
    assert!(
        source(&editor, cx).ends_with("\n\nb\n\n| x | y |\n| --- | --- |\n| 1 | 2 |"),
        "{}",
        source(&editor, cx)
    );
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), original, "paste is one undo step");
}

fn paste(cx: &mut VisualTestContext, text: &str, plain: bool) {
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.into()));
    keys(cx, if plain { "M-shift-v" } else { "M-v" });
}

#[gpui::test]
fn paste_converts_multi_block_markdown(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "xy");
    caret_at(&editor, cx, 0, 1);
    paste(cx, "**p1**\n\n# H\n\n- a\n- b\n\np2", false);
    assert_eq!(source(&editor, cx), "x**p1**\n\n# H\n\n- a\n- b\n\np2y");
    type_text(cx, "Z");
    assert_eq!(source(&editor, cx), "x**p1**\n\n# H\n\n- a\n- b\n\np2Zy");
    keys(cx, "M-z");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "xy", "paste is one undo step");
    // Structure only (no paragraph at either end).
    paste(cx, "# H\n\n- a", false);
    assert_eq!(source(&editor, cx), "x\n\n# H\n\n- a\n\ny");
}

#[gpui::test]
fn single_line_and_plain_paste_stay_inline(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "xy");
    caret_at(&editor, cx, 0, 1);
    paste(cx, "# not a heading", false);
    assert_eq!(source(&editor, cx), "x# not a headingy");
    keys(cx, "M-z");
    paste(cx, "# H\n\n- a", true);
    let src = source(&editor, cx);
    assert!(
        !src.contains("\n# H"),
        "plain paste keeps markers as text: {src:?}"
    );
    // The blank line of the pasted text is an empty paragraph, kept in the
    // source (canonical source fidelity).
    assert_eq!(src, "x# H\n\n\n\n\\- ay", "markers stay text");
}

/// Spacers are sized from top-to-next-top distances, so a block far down
/// sits at the same y whether the blocks above it are culled or not.
#[gpui::test]
fn culled_spacers_keep_block_positions(cx: &mut TestAppContext) {
    let doc: String = (0..300)
        .map(|i| match i % 3 {
            0 => format!("## Heading {i}\n\n"),
            1 => format!("- item {i}\n\n---\n\n"),
            _ => format!("paragraph {i}\n\n"),
        })
        .collect();
    let (editor, cx) = open(cx, &doc);
    // A text leaf well down the document (rules are atoms with no layout).
    let (target, id) = editor.read_with(cx, |e, _| {
        let doc = &e.model().doc;
        doc.leaves()
            .iter()
            .enumerate()
            .skip(250)
            .find(|(_, id)| doc.inline(**id).is_some())
            .map(|(ix, id)| (ix, *id))
            .unwrap()
    });
    caret_at(&editor, cx, target, 0);
    draw(cx);
    // A frame with culling off (no visible span yet) lays out everything.
    editor.update(cx, |e, cx| {
        e.cull.borrow_mut().visible = None;
        cx.notify();
    });
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    let full = editor.read_with(cx, |e, _| {
        e.frame.borrow().leaf(id).map(|l| l.bounds().top())
    });
    let full = full.expect("unculled frame");
    draw(cx);
    draw(cx);
    let (rendered, culled) = editor.read_with(cx, |e, _| {
        (
            e.cull.borrow().rendered,
            e.frame.borrow().leaf(id).map(|l| l.bounds().top()),
        )
    });
    assert!(rendered < 300, "culling active ({rendered})");
    let culled = culled.expect("caret block pinned");
    assert!((culled - full).abs() < px(0.5), "{culled:?} vs {full:?}");
}

#[gpui::test]
fn end_at_soft_wrap_stays_on_the_visual_line(cx: &mut TestAppContext) {
    let long = "word ".repeat(60);
    let (editor, cx) = open(cx, long.trim_end());
    caret_at(&editor, cx, 0, 0);
    draw(cx);
    keys(cx, "end");
    let (line_top, caret_top, offset) = editor.read_with(cx, |e, _| {
        let f = e.frame.borrow();
        let c = e.model().caret().unwrap();
        let leaf = f.leaf(c.block).unwrap();
        (
            leaf.caret_point(0).y,
            leaf.caret_point(c.offset).y,
            c.offset,
        )
    });
    assert!(offset > 0 && offset < long.trim_end().len(), "{offset}");
    assert_eq!(caret_top, line_top, "End stays on the first visual line");
    keys(cx, "home");
    assert_eq!(caret_leaf(&editor, cx), Some(0));
    assert_eq!(
        editor.read_with(cx, |e, _| e.model().caret().unwrap().offset),
        0
    );
}

/// With the default (editor-owned) scroll handle, caret-into-view is
/// consumed without a scroll owner (no panic, flag cleared).
#[gpui::test]
fn reveal_without_scroll_handle_is_a_noop(cx: &mut TestAppContext) {
    let doc: String = (0..400).map(|i| format!("p {i}\n\n")).collect();
    let (editor, cx) = open(cx, doc.trim_end());
    caret_at(&editor, cx, 399, 0);
    draw(cx);
    draw(cx);
    // The editor owns a default scroll handle (host-contract surface), so the
    // request is consumed against it; an owner may replace it.
    assert!(editor.read_with(cx, |e, _| !e.reveal.get()));
}

#[gpui::test]
fn code_fence_input_rule_and_code_editing(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "");
    type_text(cx, "```rust");
    keys(cx, "enter");
    assert_eq!(source(&editor, cx), "```rust\n\n```");
    type_text(cx, "fn a() {");
    keys(cx, "enter tab");
    type_text(cx, "x");
    keys(cx, "enter");
    type_text(cx, "}");
    assert_eq!(source(&editor, cx), "```rust\nfn a() {\n    x\n}\n```");
    // The renderer draws the code (highlighted) and reports its layout.
    draw(cx);
    assert!(editor.read_with(cx, |e, _| {
        let c = e.model().caret().unwrap();
        e.frame.borrow().caret_bounds(c, px(1.)).is_some()
    }));
    // IME inside code.
    cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.replace_and_mark_text_in_range(None, "ni", None, window, cx);
            e.replace_and_mark_text_in_range(None, "你", None, window, cx);
            e.replace_text_in_range(None, "你", window, cx);
        })
    });
    assert_eq!(source(&editor, cx), "```rust\nfn a() {\n    x\n}你\n```");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "```rust\nfn a() {\n    x\n}\n```");
    // Arrow down past the end leaves the block.
    keys(cx, "down");
    type_text(cx, "after");
    assert_eq!(
        source(&editor, cx),
        "```rust\nfn a() {\n    x\n}\n```\n\nafter"
    );
}

#[gpui::test]
fn exiting_code_block_then_typing_is_two_undo_steps(cx: &mut TestAppContext) {
    for exit in ["enter enter", "down"] {
        let (editor, cx) = open(cx, "```\ncode\n```");
        let id = editor.read_with(cx, |e, _| {
            e.model().document().leaves().next().unwrap().id()
        });
        editor.update(cx, |e, _| {
            e.model
                .set_selection(BlockSelection::caret(BlockPosition::new(id, 4)))
                .unwrap()
        });
        keys(cx, exit);
        type_text(cx, "after");
        assert_eq!(source(&editor, cx), "```\ncode\n```\n\nafter", "{exit}");
        keys(cx, "M-z");
        assert!(
            !source(&editor, cx).contains("after"),
            "{exit}: typing undone first"
        );
        assert_eq!(
            editor.read_with(cx, |e, _| e.model().document().leaves().count()),
            2,
            "{exit}"
        );
        keys(cx, "M-z");
        assert_eq!(
            editor.read_with(cx, |e, _| e.model().document().leaves().count()),
            1,
            "{exit}"
        );
    }
}

/// With the host's highlighter the engine draws code blocks itself: the highlighter sees the
/// language and the code, runs again only when they change, and the caret and clicks land in
/// the code it drew.
#[gpui::test]
fn the_hosts_highlighter_highlights_code_blocks(cx: &mut TestAppContext) {
    use std::sync::{Arc, Mutex};
    let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
    let (editor, cx) = open(cx, "```rust\nfn a\n```\n\nafter");
    let log = seen.clone();
    let highlighter: crate::CodeHighlightFn = Arc::new(move |lang: &str, code: &str| {
        log.lock()
            .unwrap()
            .push((lang.to_string(), code.to_string()));
        vec![(
            0..2,
            gpui::HighlightStyle {
                color: Some(gpui::red()),
                ..Default::default()
            },
        )]
    });
    editor.update(cx, |e, cx| e.set_code_highlighter(Some(highlighter), cx));
    draw(cx);
    draw(cx);
    assert_eq!(
        *seen.lock().unwrap(),
        vec![("rust".to_string(), "fn a".to_string())],
        "asked once for the block, not again for an unchanged frame"
    );
    // The caret moves along the code the engine drew, and a click lands in it.
    let id = editor.read_with(cx, |e, _| {
        e.model().document().leaves().next().unwrap().id()
    });
    let (start, end) = editor.read_with(cx, |e, _| {
        let f = e.frame.borrow();
        let leaf = f.leaf(id).expect("the code block is laid out");
        (leaf.caret_point(0), leaf.caret_point(4))
    });
    assert!(end.x > start.x && end.y == start.y, "{start:?} {end:?}");
    let at = gpui::point(end.x - px(1.), end.y + px(2.));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    let caret = editor.read_with(cx, |e, _| e.model().caret().unwrap());
    assert_eq!((caret.block, caret.offset), (id, 4));
    // An edit re-highlights the new code; frames with nothing new don't.
    type_text(cx, "()");
    let calls = seen.lock().unwrap().len();
    draw(cx);
    draw(cx);
    let seen_now = seen.lock().unwrap().clone();
    assert_eq!(
        seen_now.last().cloned(),
        Some(("rust".to_string(), "fn a()".to_string()))
    );
    assert_eq!(seen_now.len(), calls, "{seen_now:?}");
    // Cleared, the highlighter isn't asked again, and the block is still laid out.
    editor.update(cx, |e, cx| e.set_code_highlighter(None, cx));
    type_text(cx, "x");
    draw(cx);
    assert_eq!(seen.lock().unwrap().len(), calls);
    assert!(editor.read_with(cx, |e, _| e.frame.borrow().leaf(id).is_some()));
}

#[gpui::test]
fn code_fence_with_space_converts(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "");
    type_text(cx, "``` ");
    type_text(cx, "code");
    assert_eq!(source(&editor, cx), "```\ncode\n```");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "```\n\n```");
    keys(cx, "M-z");
    assert_eq!(
        source(&editor, cx),
        "\\`\\`\\` ",
        "undo restores the typed fence"
    );
}

/// Review fix: typing over a node-selected table replaces it with a
/// paragraph holding the text, as one undo step.
#[gpui::test]
fn typing_over_selected_table_replaces_it(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, TABLE_DOC);
    let original = source(&editor, cx);
    let last = editor.read_with(cx, |e, _| e.model().document().leaves().count() - 1);
    caret_at(&editor, cx, last, 0);
    keys(cx, "backspace");
    type_text(cx, "z");
    assert_eq!(source(&editor, cx), "a\n\nz\n\nb");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), original, "one undo step");
    keys(cx, "M-shift-z");
    assert_eq!(source(&editor, cx), "a\n\nz\n\nb", "redo replays both");
}

/// Phase 4d (#3113 semantics): an inline atom is one editing unit.
#[gpui::test]
fn inline_atom_is_one_unit(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "a![pic](x.png)b");
    caret_at(&editor, cx, 0, 1);
    // Shift+Right selects the whole atom; copy gives its Markdown.
    keys(cx, "shift-right");
    let (anchor, head) = editor.read_with(cx, |e, _| match e.model().selection() {
        BlockSelection::Text { anchor, head } => (anchor.offset, head.offset),
        _ => panic!("text selection"),
    });
    assert_eq!((anchor, head), (1, 4));
    keys(cx, "M-c");
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert_eq!(copied, "![pic](x.png)");
    // Right moves over it in one step; Backspace removes it whole; undo restores.
    caret_at(&editor, cx, 0, 1);
    keys(cx, "right");
    assert_eq!(
        editor.read_with(cx, |e, _| e.model().caret().unwrap().offset),
        4
    );
    keys(cx, "backspace");
    assert_eq!(source(&editor, cx), "ab");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "a![pic](x.png)b");
    // Typing next to it never merges into it.
    caret_at(&editor, cx, 0, 4);
    type_text(cx, "c");
    assert_eq!(source(&editor, cx), "a![pic](x.png)cb");
    // Cut of a selection holding it, then paste, round-trips.
    caret_at(&editor, cx, 0, 0);
    keys(cx, "shift-right shift-right shift-right M-x");
    assert_eq!(source(&editor, cx), "b");
    keys(cx, "M-v");
    assert_eq!(source(&editor, cx), "a![pic](x.png)cb");
}

/// Paragraphs with inline code render through the single-`Inline` path in
/// the editor, so they report a layout (caret, clicks, up/down).
#[gpui::test]
fn inline_code_paragraph_is_laid_out(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "a `b` c");
    draw(cx);
    let at = editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().next().unwrap().id();
        let f = e.frame.borrow();
        let leaf = f
            .leaf(id)
            .expect("inline-code paragraph reports its layout");
        let p = leaf.caret_point(3);
        gpui::point(p.x + px(0.5), p.y + leaf.line_height() / 2.)
    });
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(
        editor.read_with(cx, |e, _| e.model().caret().unwrap().offset),
        3
    );
}

/// Window point at the middle of the inline atom starting at `offset` in the
/// first leaf.
fn atom_point(
    editor: &Entity<BlockEditorState>,
    cx: &mut VisualTestContext,
    offset: usize,
) -> gpui::Point<gpui::Pixels> {
    draw(cx);
    editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().next().unwrap().id();
        let f = e.frame.borrow();
        let leaf = f.leaf(id).expect("mixed paragraph reports its pieces");
        let l = leaf.caret_point(offset);
        let r = leaf.caret_point(offset + 3);
        gpui::point((l.x + r.x) / 2., l.y + leaf.line_height() / 2.)
    })
}

#[gpui::test]
fn image_paragraph_has_caret_clicks_and_atom_selection(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "ab![pic](x.png)cd\n\nnext");
    draw(cx);
    // Laid out: carets before and after the atom are distinct, text after
    // the image is right of it.
    let (before, after, end) = editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().next().unwrap().id();
        let f = e.frame.borrow();
        let leaf = f.leaf(id).expect("mixed paragraph reports its pieces");
        (
            leaf.caret_point(2),
            leaf.caret_point(5),
            leaf.caret_point(7),
        )
    });
    assert!(
        after.x >= before.x && end.x > after.x,
        "{before:?} {after:?} {end:?}"
    );
    // Click in the text after the image places the caret there.
    let at = gpui::point(end.x - px(1.), end.y + px(2.));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    let caret = editor.read_with(cx, |e, _| e.model().caret().unwrap());
    assert_eq!(caret_leaf(&editor, cx), Some(0));
    assert!(caret.offset >= 6, "{caret:?}");
    // Down goes to the next paragraph, up comes back into the mixed one.
    keys(cx, "down");
    assert_eq!(caret_leaf(&editor, cx), Some(1));
    keys(cx, "up");
    assert_eq!(caret_leaf(&editor, cx), Some(0));
    // A click on the image selects it whole.
    assert!(after.x > before.x, "the image has width");
    {
        let at = atom_point(&editor, cx, 2);
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        let sel = editor.read_with(cx, |e, _| e.model().selection().clone());
        let BlockSelection::Text { anchor, head } = sel else {
            panic!("{sel:?}")
        };
        assert_eq!((anchor.offset, head.offset), (2, 5));
        // Selection paints on the text pieces too.
        keys(cx, "shift-right shift-right");
        assert!(!editor.update(cx, |e, _| e.selection_ranges()).is_empty());
    }
}

#[gpui::test]
fn image_only_paragraph_is_laid_out(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "a\n\n![pic](x.png)\n\nb");
    draw(cx);
    let laid_out = editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().nth(1).unwrap().id();
        e.frame.borrow().leaf(id).is_some()
    });
    assert!(laid_out);
    caret_at(&editor, cx, 0, 1);
    keys(cx, "down");
    assert_eq!(caret_leaf(&editor, cx), Some(1));
    keys(cx, "down");
    assert_eq!(caret_leaf(&editor, cx), Some(2));
}

/// Inline code keeps its pill (InlineFlow) in the editor, and the caret
/// geometry follows the padded text.
#[gpui::test]
fn inline_code_keeps_pill_and_caret_geometry(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "ab `cd` ef");
    draw(cx);
    let (b, c, d) = editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().next().unwrap().id();
        let f = e.frame.borrow();
        let leaf = f.leaf(id).unwrap();
        (
            leaf.caret_point(3),
            leaf.caret_point(4),
            leaf.caret_point(5),
        )
    });
    assert!(b.x < c.x && c.x < d.x, "{b:?} {c:?} {d:?}");
    // Clicking between `c` and `d` puts the caret at 4.
    let at = gpui::point(c.x, c.y + px(3.));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(
        editor.read_with(cx, |e, _| e.model().caret().unwrap().offset),
        4
    );
    type_text(cx, "X");
    assert_eq!(source(&editor, cx), "ab `cXd` ef");
}

/// Phase 5: frames without an edit reuse the cached cull units and height
/// index (no per-frame walk of every block); an edit rebuilds them once.
#[gpui::test]
fn cull_units_are_cached_per_revision(cx: &mut TestAppContext) {
    let doc: String = (0..2000).map(|i| format!("paragraph {i}\n\n")).collect();
    let (editor, cx) = open(cx, &doc);
    draw(cx);
    draw(cx);
    let rebuilds =
        |cx: &mut VisualTestContext| editor.read_with(cx, |e, _| e.cull.borrow().index.rebuilds);
    let steady = rebuilds(cx);
    caret_at(&editor, cx, 1, 0);
    keys(cx, "down down right");
    draw(cx);
    assert_eq!(rebuilds(cx), steady, "selection changes do not rebuild");
    type_text(cx, "x");
    draw(cx);
    assert_eq!(rebuilds(cx), steady + 1, "one rebuild per edit");
    let rendered = editor.read_with(cx, |e, _| e.cull.borrow().rendered);
    assert!(rendered < 400, "culled: {rendered} of 2000 laid out");
}

/// Phase 5 accessibility: per-block roles and the D8 root value.
#[gpui::test]
fn accessibility_roles_and_cached_value(cx: &mut TestAppContext) {
    use gpui::Role;
    let (editor, cx) = open(
        cx,
        "# Title\n\ntext ![i](x.png)\n\n- a\n\n```\ncode\n```\n\n---",
    );
    draw(cx);
    let roles: Vec<_> = editor.update(cx, |e, _| {
        let blocks = e.snapshot().blocks.clone();
        blocks
            .iter()
            .map(|b| e.model.doc.kind(*b).and_then(crate::element::block_role))
            .collect()
    });
    assert_eq!(
        roles,
        vec![
            Some((Role::Heading, Some(1))),
            Some((Role::Paragraph, None)),
            Some((Role::List, None)),
            Some((Role::Code, None)),
            Some((Role::Splitter, None)),
        ]
    );
    let value = editor.read_with(cx, |e, _| e.accessible_value());
    assert_eq!(value.as_ref(), "Title\ntext \na\ncode");
    // Cached for the current revision.
    let cached = editor.read_with(cx, |e, _| {
        e.a11y_value.borrow().as_ref().map(|(rev, _)| *rev) == Some(e.model().revision())
    });
    assert!(cached);
    caret_at(&editor, cx, 0, 5);
    type_text(cx, "!");
    let edited = editor.read_with(cx, |e, _| e.accessible_value());
    assert!(edited.starts_with("Title!\n"));
}

fn leaf_text(editor: &Entity<BlockEditorState>, cx: &VisualTestContext, ix: usize) -> String {
    editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().nth(ix).unwrap().id();
        e.model.doc.leaf_text(id).unwrap_or_default().to_string()
    })
}

fn type_chars(cx: &mut VisualTestContext, text: &str) {
    for ch in text.chars() {
        type_text(cx, &ch.to_string());
    }
}

#[gpui::test]
fn inline_mark_input_rules(cx: &mut TestAppContext) {
    for (typed, expected) in [
        ("a `x`", "a `x`"),
        ("a **b**", "a **b**"),
        ("a *i*", "a *i*"),
        ("a ~~s~~", "a ~~s~~"),
    ] {
        let (editor, cx) = open(cx, "");
        type_chars(cx, typed);
        assert_eq!(source(&editor, cx), expected, "{typed}");
        let marked = &expected[2..];
        let plain = marked.trim_matches(['`', '*', '~']);
        assert_eq!(
            leaf_text(&editor, cx, 0),
            format!("a {plain}"),
            "delimiters dropped"
        );
        // Typing on is outside the span.
        type_text(cx, "z");
        assert_eq!(source(&editor, cx), format!("{expected}z"), "{typed}");
        // Undo: first the "z", then the rule (literal delimiters come back).
        keys(cx, "M-z");
        assert_eq!(source(&editor, cx), expected);
        keys(cx, "M-z");
        assert_eq!(leaf_text(&editor, cx, 0), typed, "undo restores {typed}");
    }
}

#[gpui::test]
fn inline_mark_rules_do_not_fire_in_code_or_on_padding(cx: &mut TestAppContext) {
    // Inside an inline code span: literal.
    let (editor, cx) = open(cx, "`ab`");
    caret_at(&editor, cx, 0, 1);
    type_chars(cx, "*x*");
    assert_eq!(source(&editor, cx), "`a*x*b`");
    // Space-padded and half-bold: no rule.
    let (editor, cx) = open(cx, "");
    type_chars(cx, "2 * 3 *");
    assert_eq!(leaf_text(&editor, cx, 0), "2 * 3 *");
    let (editor, cx) = open(cx, "");
    type_chars(cx, "**a*");
    assert_eq!(leaf_text(&editor, cx, 0), "**a*");
    type_text(cx, "*");
    assert_eq!(source(&editor, cx), "**a**");
}

#[gpui::test]
fn inline_code_shortcut_button_paste_and_marks(cx: &mut TestAppContext) {
    // Cmd/Ctrl-E over a selection.
    let (editor, cx) = open(cx, "a x b");
    editor.update(cx, |e, cx| {
        let id = e.model().document().leaves().next().unwrap().id();
        e.set_selection(
            BlockSelection::Text {
                anchor: BlockPosition::new(id, 2),
                head: BlockPosition::new(id, 3),
            },
            cx,
        )
        .unwrap();
    });
    keys(cx, "M-e");
    assert_eq!(source(&editor, cx), "a `x` b");
    // The story toolbar button runs the same command.
    editor.update(cx, |e, cx| {
        e.run(crate::EditorCommand::ToggleMark(crate::MarkKind::Code), cx)
            .unwrap();
    });
    assert_eq!(source(&editor, cx), "a x b");
    // Bold over code leaves the code alone.
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "a `x` b");
    keys(cx, "M-a M-b");
    assert_eq!(source(&editor, cx), "**a** `x` **b**");
    // Paste of `x` is code, and round-trips.
    let (editor, cx) = open(cx, "");
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("`x`".into()));
    keys(cx, "M-v");
    assert_eq!(source(&editor, cx), "`x`");
    assert_eq!(leaf_text(&editor, cx, 0), "x");
}

/// QA: empty paragraphs, list items, headings and table cells get a caret,
/// sized to the font (ascent + descent), not the full line box.
#[gpui::test]
fn empty_leaves_have_a_font_sized_caret(cx: &mut TestAppContext) {
    for (src, keys_) in [
        ("a", "end enter"),
        ("- a", "end enter"),
        ("# a", "end backspace"),
        ("| x | y |\n| --- | --- |\n|  | 2 |", ""),
    ] {
        let (editor, cx) = open(cx, src);
        caret_at(&editor, cx, if src.starts_with('|') { 2 } else { 0 }, 0);
        if !keys_.is_empty() {
            keys(cx, keys_);
        }
        draw(cx);
        let (caret, line) = editor.read_with(cx, |e, _| {
            let c = e.model().caret().unwrap();
            let f = e.frame.borrow();
            let leaf = f.leaf(c.block).expect("empty leaf is laid out");
            assert!(e.model().document().leaves().count() > 0);
            (f.caret_bounds(c, px(1.)).unwrap(), leaf.bounds())
        });
        assert!(caret.size.height > px(0.), "{src}");
        assert!(
            caret.size.height < line.size.height,
            "{src}: caret {caret:?} line {line:?}"
        );
        assert!(line.contains(&caret.center()), "{src}");
    }
}

/// QA: a click anywhere in an empty cell's area puts the caret in that cell,
/// and Backspace after a table selects the table node, then deletes it.
#[gpui::test]
fn empty_cell_click_and_table_node_backspace(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "| x | y |\n| --- | --- |\n|  |  |\n\nb");
    let (cell, at) = editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().nth(3).unwrap().id();
        let b = e.frame.borrow().leaf(id).unwrap().bounds();
        (id, gpui::point(b.left() + px(2.), b.center().y))
    });
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert_eq!(
        editor.read_with(cx, |e, _| e.model().caret().map(|c| c.block)),
        Some(cell)
    );
    caret_at(&editor, cx, 4, 0);
    keys(cx, "backspace");
    assert!(editor.read_with(cx, |e, _| matches!(
        e.model().selection(),
        BlockSelection::Blocks { .. }
    )));
    assert!(
        source(&editor, cx).contains("| x |"),
        "first Backspace only selects"
    );
    keys(cx, "backspace");
    assert_eq!(source(&editor, cx), "b");
}

/// QA: the block handle. A click on a table's corner handle, or in the left
/// edge of a code block (left of its text), selects it as a node; Backspace then deletes it.
#[gpui::test]
fn left_edge_click_node_selects_table_and_code_block(cx: &mut TestAppContext) {
    for src in [
        "a\n\n| x | y |\n| --- | --- |\n| 1 | 2 |\n\nb",
        "a\n\n```\ncode\n```\n\nb",
    ] {
        let (editor, cx) = open(cx, src);
        let at = if src.contains('|') {
            table_handle_point(&editor, cx)
        } else {
            editor.read_with(cx, |e, _| {
                let id = e.model().document().leaves().nth(1).unwrap().id();
                let b = e.frame.borrow().leaf(id).unwrap().bounds();
                gpui::point(b.left() - px(4.), b.center().y)
            })
        };
        assert!(at.x > px(0.), "{src}: the handle is inside the editor");
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        draw(cx);
        assert!(
            editor.read_with(cx, |e, _| matches!(
                e.model().selection(),
                BlockSelection::Blocks { .. }
            )),
            "{src}"
        );
        keys(cx, "backspace");
        assert_eq!(source(&editor, cx), "a\n\nb", "{src}");
    }
}

#[gpui::test]
fn double_and_triple_click_select_word_and_block(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "hello brave world");
    let at = editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().next().unwrap().id();
        let p = e.frame.borrow().leaf(id).unwrap().caret_point(8);
        gpui::point(p.x, p.y + px(4.))
    });
    cx.simulate_event(gpui::MouseDownEvent {
        position: at,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    keys(cx, "M-c");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).unwrap(),
        "brave"
    );
    cx.simulate_event(gpui::MouseDownEvent {
        position: at,
        button: MouseButton::Left,
        click_count: 3,
        ..Default::default()
    });
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    keys(cx, "M-c");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).unwrap(),
        "hello brave world"
    );
}

#[gpui::test]
fn word_motion_and_word_selection(cx: &mut TestAppContext) {
    let w = if cfg!(target_os = "macos") {
        "alt"
    } else {
        "ctrl"
    };
    let (editor, cx) = open(cx, "hello brave world");
    caret_at(&editor, cx, 0, 0);
    keys(cx, &format!("{w}-right"));
    assert_eq!(
        editor.read_with(cx, |e, _| e.model().caret().unwrap().offset),
        5
    );
    keys(cx, &format!("{w}-shift-right M-b"));
    assert_eq!(source(&editor, cx), "hello **brave** world");
    keys(cx, &format!("end {w}-left"));
    assert_eq!(
        editor.read_with(cx, |e, _| e.model().caret().unwrap().offset),
        12
    );
}

/// QA bold report: typing `**bold** and `code` and *it* end` one character
/// at a time through the platform input path (`replace_text_in_range` with
/// the range the platform read back), after a paragraph, after a heading,
/// into an emptied heading, and into a heading that was empty to begin with.
#[gpui::test]
fn inline_rules_through_the_platform_input_path(cx: &mut TestAppContext) {
    let typed = "**bold** and `code` and *it* end";
    let want = "**bold** and `code` and *it* end";
    for (src, leaf, off, prep, expected) in [
        (
            "Type here.\n\n## Lists\n\n- Bullet one",
            0,
            10,
            "end enter",
            format!("Type here.\n\n{want}\n\n## Lists\n\n- Bullet one"),
        ),
        (
            "Type here.\n\n## Lists\n\n- Bullet one",
            1,
            5,
            "end enter",
            format!("Type here.\n\n## Lists\n\n{want}\n\n- Bullet one"),
        ),
        // D19: Backspace that empties a heading leaves a paragraph.
        (
            "# Title\n\n## x\n\nUndo",
            1,
            1,
            "backspace",
            format!("# Title\n\n{want}\n\nUndo"),
        ),
        // An empty heading (from source) still takes the typed rules.
        (
            "# Title\n\n## \n\nUndo",
            1,
            0,
            "end",
            format!("# Title\n\n## {want}\n\nUndo"),
        ),
    ] {
        let (editor, cx) = open(cx, src);
        caret_at(&editor, cx, leaf, off);
        keys(cx, prep);
        for ch in typed.chars() {
            cx.update(|window, cx| {
                editor.update(cx, |e, cx| {
                    let r = e.selected_text_range(false, window, cx).map(|s| s.range);
                    e.replace_text_in_range(r, &ch.to_string(), window, cx)
                })
            });
            draw(cx);
        }
        assert_eq!(source(&editor, cx), expected);
    }
}

fn ime_type(editor: &Entity<BlockEditorState>, cx: &mut VisualTestContext, typed: &str) {
    for ch in typed.chars() {
        cx.update(|window, cx| {
            editor.update(cx, |e, cx| {
                let r = e.selected_text_range(false, window, cx).map(|s| s.range);
                e.replace_text_in_range(r, &ch.to_string(), window, cx)
            })
        });
        draw(cx);
    }
}

#[gpui::test]
fn d13_default_block_and_link_rules(cx: &mut TestAppContext) {
    for (typed, then, expected) in [
        ("[ ] todo", "", "Start\n\n- [ ] todo"),
        ("[x] done", "", "Start\n\n- [x] done"),
        ("- [ ] dash", "", "Start\n\n- [ ] dash"),
        ("> quoted", "", "Start\n\n> quoted"),
        ("---", "enter", "Start\n\n---"),
        (
            "see [docs](https://x.dev) now",
            "",
            "Start\n\nsee [docs](https://x.dev) now",
        ),
    ] {
        let (editor, cx) = open(cx, "Start");
        caret_at(&editor, cx, 0, 5);
        keys(cx, "end enter");
        ime_type(&editor, cx, typed);
        if !then.is_empty() {
            keys(cx, then);
        }
        assert_eq!(source(&editor, cx).trim_end(), expected, "typing {typed:?}");
    }
}

#[gpui::test]
fn d13_each_rule_is_one_undo_step(cx: &mut TestAppContext) {
    for (typed, literal) in [("[x] ", "\\[x\\]"), ("> ", "\\>"), ("[a](u)", "\\[a\\](u)")] {
        let (editor, cx) = open(cx, "Start");
        caret_at(&editor, cx, 0, 5);
        keys(cx, "end enter");
        ime_type(&editor, cx, typed);
        keys(cx, &format!("{M}-z"));
        let got = source(&editor, cx);
        assert_eq!(
            got.trim_end(),
            format!("Start\n\n{literal}"),
            "undo {typed:?}"
        );
    }
}

#[gpui::test]
fn d13_rules_can_be_disabled(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "Start");
    editor.update(cx, |e, _| e.set_input_rules([]));
    caret_at(&editor, cx, 0, 5);
    keys(cx, "end enter");
    ime_type(&editor, cx, "# **b** ");
    let got = source(&editor, cx);
    assert!(!got.contains("\n# "), "{got:?}");
    assert!(
        got.contains("\\*\\*b\\*\\*") || got.contains("\\*\\*b"),
        "{got:?}"
    );
}

#[gpui::test]
fn d14_set_task_checked_is_one_undo_step(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "- [ ] a");
    caret_at(&editor, cx, 0, 1);
    let leaf = editor.read_with(cx, |e, _| e.model.caret().unwrap().block);
    editor.update(cx, |e, cx| e.set_task_checked(leaf, true, cx));
    assert_eq!(source(&editor, cx).trim_end(), "- [x] a");
    keys(cx, &format!("{M}-z"));
    assert_eq!(source(&editor, cx).trim_end(), "- [ ] a");
}

#[gpui::test]
fn d14_task_and_link_round_trip(cx: &mut TestAppContext) {
    for src in [
        "- [ ] open\n- [x] done\n  - [ ] nested",
        "1. [x] first\n2. [ ] second",
        "see [docs](https://x.dev) and [t](https://u \"Title\")",
    ] {
        let (editor, cx) = open(cx, src);
        assert_eq!(source(&editor, cx).trim_end(), src, "round trip");
    }
    // D15: an unmodelled construct stays literal text and is escaped on save.
    let (editor, cx) = open(cx, "> [x] not a task");
    assert_eq!(source(&editor, cx).trim_end(), "> \\[x\\] not a task");
    {}
}

fn event_log(
    editor: &Entity<BlockEditorState>,
    cx: &mut VisualTestContext,
) -> std::rc::Rc<std::cell::RefCell<Vec<crate::BlockEditorEvent>>> {
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let l = log.clone();
    cx.update(|_, cx| {
        cx.subscribe(editor, move |_, event: &crate::BlockEditorEvent, _| {
            l.borrow_mut().push(event.clone());
        })
        .detach();
    });
    log
}

fn first_line_point(
    editor: &Entity<BlockEditorState>,
    cx: &VisualTestContext,
    leaf: usize,
    dx: Pixels,
) -> gpui::Point<Pixels> {
    editor.read_with(cx, |e, _| {
        let f = e.frame.borrow();
        let l = &f.leaves[leaf];
        l.bounds().origin + gpui::point(dx, l.line_height() / 2.)
    })
}

#[gpui::test]
fn d14_click_task_checkbox_toggles_in_one_undo_step(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "- [ ] a\n- [x] b");
    let p = first_line_point(&editor, cx, 0, px(-10.));
    cx.simulate_click(p, Modifiers::none());
    draw(cx);
    assert_eq!(source(&editor, cx).trim_end(), "- [x] a\n- [x] b");
    let p = first_line_point(&editor, cx, 1, px(-10.));
    cx.simulate_click(p, Modifiers::none());
    draw(cx);
    assert_eq!(source(&editor, cx).trim_end(), "- [x] a\n- [ ] b");
    keys(cx, &format!("{M}-z"));
    assert_eq!(source(&editor, cx).trim_end(), "- [x] a\n- [x] b");
    keys(cx, &format!("{M}-z"));
    assert_eq!(source(&editor, cx).trim_end(), "- [ ] a\n- [x] b");
    // A click in the text still places the caret.
    let p = first_line_point(&editor, cx, 0, px(1.));
    cx.simulate_click(p, Modifiers::none());
    assert_eq!(source(&editor, cx).trim_end(), "- [ ] a\n- [x] b");
}

#[gpui::test]
fn d14_hover_and_secondary_click_on_link(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "[docs](https://x.dev) tail");
    let log = event_log(&editor, cx);
    let on = first_line_point(&editor, cx, 0, px(4.));
    cx.simulate_mouse_move(on, None, Modifiers::none());
    assert_eq!(
        editor.read_with(cx, |e, _| e.hovered_link().cloned()),
        Some("https://x.dev".into())
    );
    let off = first_line_point(&editor, cx, 0, px(500.));
    cx.simulate_mouse_move(off, None, Modifiers::none());
    assert_eq!(editor.read_with(cx, |e, _| e.hovered_link().cloned()), None);
    // A plain click edits; Cmd/Ctrl+click emits LinkClicked, no edit.
    let before = editor.read_with(cx, |e, _| e.model.selection.clone());
    cx.simulate_click(on, secondary_modifier());
    let clicked: Vec<_> = log
        .borrow()
        .iter()
        .filter_map(|e| match e {
            crate::BlockEditorEvent::LinkClicked { url } => Some(url.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(clicked, vec![gpui::SharedString::from("https://x.dev")]);
    assert_eq!(
        editor.read_with(cx, |e, _| e.model.selection.clone()),
        before
    );
    cx.simulate_click(on, Modifiers::none());
    assert_eq!(
        log.borrow()
            .iter()
            .filter(|e| matches!(e, crate::BlockEditorEvent::LinkClicked { .. }))
            .count(),
        1
    );
}

#[gpui::test]
fn d14_cmd_k_requests_popover_and_set_link_edits(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "hello world");
    let log = event_log(&editor, cx);
    // Add: select "world", Cmd/Ctrl+K, host calls set_link.
    editor.update(cx, |e, _| {
        let b = e.model.caret().unwrap().block;
        let _ = e.model.set_selection(BlockSelection::Text {
            anchor: BlockPosition::new(b, 6),
            head: BlockPosition::new(b, 11),
        });
    });
    keys(cx, &format!("{M}-k"));
    assert!(
        log.borrow()
            .iter()
            .any(|e| matches!(e, crate::BlockEditorEvent::EditLinkRequested { url: None }))
    );
    editor.update(cx, |e, cx| e.set_link(Some("https://a.dev"), cx));
    assert_eq!(
        source(&editor, cx).trim_end(),
        "hello [world](https://a.dev)"
    );
    // Edit: caret inside the link, Cmd/Ctrl+K reports the current url.
    caret_at(&editor, cx, 0, 8);
    keys(cx, &format!("{M}-k"));
    assert!(log.borrow().iter().any(|e| matches!(
        e,
        crate::BlockEditorEvent::EditLinkRequested { url: Some(u) } if u == "https://a.dev"
    )));
    editor.update(cx, |e, cx| e.set_link(Some("https://b.dev"), cx));
    assert_eq!(
        source(&editor, cx).trim_end(),
        "hello [world](https://b.dev)"
    );
    // Remove at caret, then undo is one step each.
    caret_at(&editor, cx, 0, 8);
    editor.update(cx, |e, cx| e.set_link(None, cx));
    assert_eq!(source(&editor, cx).trim_end(), "hello world");
    keys(cx, &format!("{M}-z"));
    assert_eq!(
        source(&editor, cx).trim_end(),
        "hello [world](https://b.dev)"
    );
    keys(cx, &format!("{M}-z"));
    assert_eq!(
        source(&editor, cx).trim_end(),
        "hello [world](https://a.dev)"
    );
}

#[gpui::test]
fn d14_toolbar_task_toggle(cx: &mut TestAppContext) {
    // The story's Task button runs `EditorCommand::ToggleTask`.
    let (editor, cx) = open(cx, "- a");
    caret_at(&editor, cx, 0, 1);
    editor.update(cx, |e, cx| {
        let _ = e.run(crate::EditorCommand::ToggleTask, cx);
    });
    assert_eq!(source(&editor, cx).trim_end(), "- [ ] a");
    editor.update(cx, |e, cx| {
        let _ = e.run(crate::EditorCommand::ToggleTask, cx);
    });
    assert_eq!(source(&editor, cx).trim_end(), "- a");
}

fn caret_cell(editor: &Entity<BlockEditorState>, cx: &VisualTestContext) -> Option<(usize, usize)> {
    editor.read_with(cx, |e, _| {
        let (table, cell) = e.model.current_cell()?;
        crate::table::cell_coords(&e.model.doc, table, cell)
    })
}

#[gpui::test]
fn d13_table_rule_on_enter(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "Start");
    caret_at(&editor, cx, 0, 5);
    keys(cx, "end enter");
    ime_type(&editor, cx, "| Name | **Age** |");
    // Not on the closing '|': still a paragraph.
    assert_eq!(source(&editor, cx), "Start\n\n\\| Name \\| **Age** \\|");
    keys(cx, "enter");
    assert_eq!(
        source(&editor, cx).trim_end(),
        "Start\n\n| Name | **Age** |\n| --- | --- |\n|  |  |"
    );
    assert_eq!(caret_cell(&editor, cx), Some((1, 0)));
    ime_type(&editor, cx, "Ann");
    assert!(source(&editor, cx).contains("| Ann |  |"));
    keys(cx, &format!("{M}-z"));
    keys(cx, &format!("{M}-z"));
    assert_eq!(source(&editor, cx), "Start\n\n\\| Name \\| **Age** \\|");
    // A one-cell row and a non-row are handled; disabled rule types literally.
    let (editor, cx) = open(cx, "| solo |");
    caret_at(&editor, cx, 0, 8);
    keys(cx, "enter");
    assert_eq!(source(&editor, cx).trim_end(), "| solo |\n| --- |\n|  |");
    let (editor, cx) = open(cx, "a | b |");
    caret_at(&editor, cx, 0, 7);
    keys(cx, "enter");
    assert!(!source(&editor, cx).contains("---"));
}

#[gpui::test]
fn d13_enter_in_tables(cx: &mut TestAppContext) {
    let src = "| h1 | h2 |\n| --- | --- |\n| a | b |\n| c | d |";
    let (editor, cx) = open(cx, src);
    // Header (0,1) -> next row, same column; no undo step.
    caret_at(&editor, cx, 1, 1);
    keys(cx, "enter");
    assert_eq!(caret_cell(&editor, cx), Some((1, 1)));
    assert_eq!(source(&editor, cx).trim_end(), src);
    keys(cx, "enter");
    assert_eq!(caret_cell(&editor, cx), Some((2, 1)));
    // Last row: append an empty row, caret in its first cell.
    keys(cx, "enter");
    assert_eq!(caret_cell(&editor, cx), Some((3, 0)));
    assert_eq!(source(&editor, cx).trim_end(), format!("{src}\n|  |  |"));
    // All-empty row: removed, caret in a new paragraph after the table.
    keys(cx, "enter");
    assert_eq!(caret_cell(&editor, cx), None);
    ime_type(&editor, cx, "after");
    assert_eq!(source(&editor, cx).trim_end(), format!("{src}\n\nafter"));
    // One undo step each.
    keys(cx, &format!("{M}-z"));
    keys(cx, &format!("{M}-z"));
    assert_eq!(source(&editor, cx).trim_end(), format!("{src}\n|  |  |"));
    keys(cx, &format!("{M}-z"));
    assert_eq!(source(&editor, cx).trim_end(), src);
}

#[gpui::test]
fn d13_shift_enter_is_a_cell_soft_break(cx: &mut TestAppContext) {
    let src = "| h |\n| --- |\n| ab |";
    let (editor, cx) = open(cx, src);
    caret_at(&editor, cx, 1, 1);
    keys(cx, "shift-enter");
    assert_eq!(source(&editor, cx).trim_end(), "| h |\n| --- |\n| a<br>b |");
    keys(cx, &format!("{M}-z"));
    assert_eq!(source(&editor, cx).trim_end(), src);
    // Round trip.
    let br = "| x<br>y | z |\n| --- | --- |\n| 1<br>2<br>3 |  |";
    let (editor, cx) = open(cx, br);
    assert_eq!(source(&editor, cx).trim_end(), br);
    // Tab unchanged: next cell, text selected.
    caret_at(&editor, cx, 0, 0);
    keys(cx, "tab");
    assert_eq!(caret_cell(&editor, cx), Some((0, 1)));
}

#[gpui::test]
fn d13_leave_table_with_down_or_secondary_enter(cx: &mut TestAppContext) {
    let src = "| h |\n| --- |\n| a |";
    // Cmd/Ctrl+Enter with no block after: creates a paragraph (undoable).
    let (editor, cx) = open(cx, src);
    caret_at(&editor, cx, 0, 1);
    keys(cx, &format!("{M}-enter"));
    assert_eq!(caret_cell(&editor, cx), None);
    ime_type(&editor, cx, "p");
    assert_eq!(source(&editor, cx).trim_end(), format!("{src}\n\np"));
    // Down past the last row into an existing paragraph: no new block.
    let (editor, cx) = open(cx, &format!("{src}\n\nnext"));
    caret_at(&editor, cx, 1, 1);
    keys(cx, "down");
    assert_eq!(caret_cell(&editor, cx), None);
    assert_eq!(source(&editor, cx).trim_end(), format!("{src}\n\nnext"));
    ime_type(&editor, cx, "X");
    assert_eq!(source(&editor, cx).trim_end(), format!("{src}\n\nXnext"));
    // Down with nothing after creates one; one undo removes it.
    let (editor, cx) = open(cx, src);
    caret_at(&editor, cx, 1, 1);
    keys(cx, "down");
    assert_eq!(caret_cell(&editor, cx), None);
    assert_eq!(source(&editor, cx).trim_end(), src);
    keys(cx, &format!("{M}-z"));
    assert_eq!(
        caret_cell(&editor, cx),
        Some((1, 0)).or(caret_cell(&editor, cx))
    );
}

fn src_after(
    editor: &Entity<BlockEditorState>,
    cx: &mut VisualTestContext,
    ks: &str,
    typed: &str,
) -> String {
    if !ks.is_empty() {
        keys(cx, ks);
    }
    ime_type(editor, cx, typed);
    source(editor, cx).trim_end().to_string()
}

#[gpui::test]
fn d16_blockquote_exit(cx: &mut TestAppContext) {
    // Enter twice at the end leaves the quote; one undo step back.
    let (editor, cx) = open(cx, "> a");
    caret_at(&editor, cx, 0, 1);
    assert_eq!(src_after(&editor, cx, "enter enter", "x"), "> a\n\nx");
    keys(cx, &format!("{M}-z"));
    keys(cx, &format!("{M}-z"));
    assert_eq!(src_after(&editor, cx, "", "y"), "> a\n>\n> y");
    // In the middle: split around a new paragraph.
    let (editor, cx) = open(cx, "> a\n>\n> b");
    caret_at(&editor, cx, 0, 1);
    assert_eq!(
        src_after(&editor, cx, "enter enter", "x"),
        "> a\n\nx\n\n> b"
    );
    // A list in a quote: the list first, then the quote.
    let (editor, cx) = open(cx, "> - a");
    caret_at(&editor, cx, 0, 1);
    keys(cx, "enter enter");
    assert_eq!(src_after(&editor, cx, "", "q"), "> - a\n>\n> q");
    keys(cx, "backspace");
    assert_eq!(src_after(&editor, cx, "enter", "x"), "> - a\n\nx");
    // Backspace at the start of the first paragraph lifts it out.
    let (editor, cx) = open(cx, "> a\n>\n> b");
    caret_at(&editor, cx, 0, 0);
    assert_eq!(src_after(&editor, cx, "backspace", ""), "a\n\n> b");
    keys(cx, &format!("{M}-z"));
    assert_eq!(source(&editor, cx).trim_end(), "> a\n>\n> b");
    let (editor, cx) = open(cx, "> only");
    caret_at(&editor, cx, 0, 0);
    assert_eq!(src_after(&editor, cx, "backspace", ""), "only");
}

#[gpui::test]
fn d16_list_item_trailing_empty_paragraph(cx: &mut TestAppContext) {
    // Enter: up one level (an empty item of its own), then out.
    let (editor, cx) = open(cx, "- a\n  - b\n\n    c");
    caret_at(&editor, cx, 2, 1);
    keys(cx, "backspace");
    assert_eq!(src_after(&editor, cx, "enter", "x"), "- a\n  - b\n  - x");
    keys(cx, &format!("{M}-z"));
    keys(cx, &format!("{M}-z"));
    assert_eq!(
        source(&editor, cx).trim_end(),
        "- a\n  - b\n\n    c".replace("c", "").trim_end()
    );
    keys(cx, "enter enter");
    assert_eq!(src_after(&editor, cx, "", "y"), "- a\n  - b\n- y");
    // After leaving a code block in an item.
    let (editor, cx) = open(cx, "- a\n\n  ```\n  code\n  ```");
    caret_at(&editor, cx, 1, 4);
    keys(cx, "enter enter");
    assert_eq!(
        src_after(&editor, cx, "enter", "x"),
        "- a\n\n  ```\n  code\n  ```\n\n- x"
    );
    // Shift+Tab and Backspace lift it too, one undo step each.
    for k in ["shift-tab", "backspace"] {
        let (editor, cx) = open(cx, "- a\n\n  b");
        caret_at(&editor, cx, 1, 1);
        keys(cx, "backspace");
        let before = source(&editor, cx);
        assert_eq!(src_after(&editor, cx, k, "x"), "- a\n- x", "{k}");
        keys(cx, &format!("{M}-z"));
        keys(cx, &format!("{M}-z"));
        assert_eq!(source(&editor, cx), before, "{k}");
    }
}

#[gpui::test]
fn d16_checkbox_click_keeps_caret_and_shows_hand(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "- [ ] a\n- [ ] bc\n\n[l](u)");
    caret_at(&editor, cx, 1, 1);
    let before = editor.read_with(cx, |e, _| e.model.selection.clone());
    let p = first_line_point(&editor, cx, 0, px(-10.));
    cx.simulate_mouse_move(p, None, Modifiers::none());
    assert!(editor.read_with(cx, |e, _| e.pointer_hand));
    cx.simulate_mouse_down(p, MouseButton::Left, Modifiers::none());
    let q = first_line_point(&editor, cx, 1, px(200.));
    cx.simulate_mouse_move(q, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(q, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert!(source(&editor, cx).starts_with("- [x] a\n- [ ] bc"));
    assert_eq!(
        editor.read_with(cx, |e, _| e.model.selection.clone()),
        before
    );
    // Text over a link: I-beam, hand only with Cmd/Ctrl held.
    let l = first_line_point(&editor, cx, 2, px(2.));
    cx.simulate_mouse_move(l, None, Modifiers::none());
    assert!(!editor.read_with(cx, |e, _| e.pointer_hand));
    cx.simulate_mouse_move(l, None, secondary_modifier());
    assert!(editor.read_with(cx, |e, _| e.pointer_hand));
}

#[gpui::test]
fn host_submit_policy_does_not_submit_composition_or_shift_enter(cx: &mut TestAppContext) {
    use crate::{BlockEditorEvent, SubmitPolicy};
    use std::{cell::Cell, rc::Rc};
    let (editor, cx) = open(cx, "draft");
    let submits = Rc::new(Cell::new(0));
    let count = submits.clone();
    let subscription = cx.update(|_, cx| {
        cx.subscribe(&editor, move |_, event: &BlockEditorEvent, _| {
            if matches!(event, BlockEditorEvent::SubmitRequested) {
                count.set(count.get() + 1);
            }
        })
    });
    editor.update(cx, |state, cx| {
        state.set_submit_policy(SubmitPolicy::Enter);
        cx.notify();
    });
    caret_at(&editor, cx, 0, 5);
    keys(cx, "enter");
    assert_eq!(submits.get(), 1);
    assert_eq!(source(&editor, cx), "draft");
    keys(cx, "M-enter");
    let after_secondary = 1 + usize::from(cfg!(target_os = "macos"));
    assert_eq!(submits.get(), after_secondary);
    assert_eq!(
        source(&editor, cx),
        if cfg!(target_os = "macos") {
            "draft"
        } else {
            "draft\n\n"
        }
    );
    keys(cx, "shift-enter");
    assert_eq!(submits.get(), after_secondary);
    cx.update(|window, cx| {
        editor.update(cx, |state, cx| {
            state.replace_and_mark_text_in_range(None, "雪", Some(0..1), window, cx);
        })
    });
    assert!(editor.read_with(cx, |state, _| state.is_composing()));
    keys(cx, "enter");
    assert_eq!(submits.get(), after_secondary);
    cx.update(|window, cx| editor.update(cx, |state, cx| state.unmark_text(window, cx)));
    keys(cx, "enter");
    assert_eq!(submits.get(), after_secondary + 1);
    editor.update(cx, |state, cx| {
        state.set_submit_policy(SubmitPolicy::ModifiedEnter);
        cx.notify();
    });
    keys(cx, "enter");
    assert_eq!(submits.get(), after_secondary + 1);
    keys(cx, "M-enter");
    assert_eq!(submits.get(), after_secondary + 2);
    drop(subscription);
}

#[gpui::test]
fn host_semantic_paste_intercepts_keyboard_and_native_action_once(cx: &mut TestAppContext) {
    use crate::ClipboardPolicy;
    use std::{cell::RefCell, rc::Rc};
    let (editor, cx) = open(cx, "draft");
    let pending = Rc::new(RefCell::new(Vec::new()));
    let captured = pending.clone();
    let subscription = cx.update(|_, cx| {
        cx.subscribe(&editor, move |_, event: &crate::BlockEditorEvent, _| {
            if let crate::BlockEditorEvent::PasteRequested { request, item } = event {
                captured.borrow_mut().push((request.clone(), item.clone()));
            }
        })
    });
    editor.update(cx, |state, _| {
        state.set_clipboard_policy(ClipboardPolicy::Host)
    });
    caret_at(&editor, cx, 0, 5);
    // TestAppContext uses its fake platform clipboard, never the OS clipboard.
    cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(" text".to_string())));
    keys(cx, "M-v");
    assert_eq!(source(&editor, cx), "draft");
    let (request, item) = pending.borrow_mut().pop().unwrap();
    assert_eq!(item.text().as_deref(), Some(" text"));
    editor.update(cx, |state, cx| {
        assert!(state.apply_paste(&request, Some(" text"), cx));
        assert!(!state.apply_paste(&request, Some(" text"), cx));
    });
    assert_eq!(source(&editor, cx), "draft text");
    cx.update(|window, cx| window.dispatch_action(Box::new(crate::actions::Paste), cx));
    draw(cx);
    let (request, _) = pending.borrow_mut().pop().unwrap();
    editor.update(cx, |state, cx| {
        assert!(state.apply_paste(&request, None, cx));
        assert!(!state.apply_paste(&request, None, cx));
    });
    assert_eq!(source(&editor, cx), "draft text");
    // OsAction/native menu uses EntityInputHandler::paste, not input::Paste.
    cx.update(|window, cx| {
        editor.update(cx, |state, cx| {
            EntityInputHandler::paste(
                state,
                gpui::ClipboardItem::new_string(" native".into()),
                window,
                cx,
            );
        })
    });
    draw(cx);
    assert_eq!(source(&editor, cx), "draft text");
    assert_eq!(pending.borrow().len(), 1);
    let (request, item) = pending.borrow_mut().pop().unwrap();
    assert_eq!(item.text().as_deref(), Some(" native"));
    editor.update(cx, |state, cx| {
        assert!(state.apply_paste(&request, item.text().as_deref(), cx))
    });
    assert_eq!(source(&editor, cx), "draft text native");
    assert!(pending.borrow().is_empty());
    drop(subscription);
}

#[gpui::test]
fn host_image_placeholder_load_and_paste_never_issue_http(cx: &mut TestAppContext) {
    use crate::ImagePolicy;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let requests = Arc::new(AtomicUsize::new(0));
    let count = requests.clone();
    cx.update(|cx| {
        cx.set_http_client(gpui::http_client::FakeHttpClient::create(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            async {
                Err(anyhow::anyhow!(
                    "fake client: outbound image loading forbidden"
                ))
            }
        }));
        crate::init_for_tests(cx);
    });
    let initial = "![alt](https://attacker.example/load)\n\n| image |\n| --- |\n| ![cell](https://attacker.example/table) |";
    let (root, cx) = cx.add_window_view(|window, cx| {
        Root(cx.new(|cx| {
            BlockEditorState::new(window, cx)
                .with_image_policy(ImagePolicy::Placeholder)
                .with_source(initial)
        }))
    });
    let editor = root.read_with(cx, |root, _| root.0.clone());
    draw(cx);
    assert_eq!(source(&editor, cx), initial);
    caret_at(&editor, cx, 0, '\u{fffc}'.len_utf8());
    editor.update(cx, |state, cx| {
        state.paste(
            gpui::ClipboardItem::new_string("![pasted](https://attacker.example/paste)".into()),
            false,
            cx,
        )
    });
    draw(cx);
    assert!(source(&editor, cx).contains("https://attacker.example/paste"));
    editor.read_with(cx, |state, _| {
        let count = state
            .model()
            .document()
            .leaves()
            .map(|leaf| {
                state
                    .model()
                    .doc()
                    .inline(leaf.id())
                    .map_or(0, |text| text.atoms().len())
            })
            .sum::<usize>();
        assert_eq!(count, 3);
    });
    editor.update(cx, |state, cx| {
        let mut range = state.capture_caret().unwrap();
        state.replace_captured(&mut range, " after", cx).unwrap();
    });
    draw(cx);
    assert!(source(&editor, cx).contains(" after"));
    assert_eq!(requests.load(Ordering::SeqCst), 0);
}

/// Exercise policy-scoped bindings through the real dispatch tree, including
/// switching back to standalone policies on the same retained editor.
#[gpui::test]
fn host_composer_key_dispatch_keeps_structural_and_cell_breaks_distinct(cx: &mut TestAppContext) {
    use crate::{BlockEditorEvent, SubmitPolicy};
    use std::{cell::Cell, rc::Rc};

    let (editor, cx) = open(cx, "draft");
    let submits = Rc::new(Cell::new(0));
    let count = submits.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&editor, move |_, event: &BlockEditorEvent, _| {
            if matches!(event, BlockEditorEvent::SubmitRequested) {
                count.set(count.get() + 1);
            }
        })
    });
    editor.update(cx, |state, cx| {
        state.set_submit_policy(SubmitPolicy::Enter);
        cx.notify();
    });
    caret_at(&editor, cx, 0, 5);
    keys(cx, "enter");
    assert_eq!(submits.get(), 1);
    assert_eq!(source(&editor, cx), "draft");
    keys(cx, "shift-enter");
    type_text(cx, "next");
    assert_eq!(source(&editor, cx), "draft\n\nnext");
    editor.update(cx, |state, cx| state.set_source("- item", cx).unwrap());
    caret_at(&editor, cx, 0, 4);
    keys(cx, "shift-enter");
    type_text(cx, "next");
    assert_eq!(source(&editor, cx), "- item\n- next");
    keys(cx, "shift-enter shift-enter");
    type_text(cx, "after");
    assert_eq!(source(&editor, cx), "- item\n- next\n\nafter");

    let table = "| h1 | h2 |\n| --- | --- |\n| ab | cd |";
    editor.update(cx, |state, cx| state.set_source(table, cx).unwrap());
    caret_at(&editor, cx, 1, 1);
    keys(cx, "shift-enter");
    assert_eq!(caret_cell(&editor, cx), Some((1, 1)));
    assert_eq!(source(&editor, cx), table);
    keys(cx, "shift-tab");
    assert_eq!(caret_cell(&editor, cx), Some((1, 0)));
    keys(cx, "tab");
    assert_eq!(caret_cell(&editor, cx), Some((1, 1)));
    keys(cx, "tab");
    assert_eq!(caret_cell(&editor, cx), Some((2, 0)));
    assert_eq!(source(&editor, cx), format!("{table}\n|  |  |"));
    keys(cx, "shift-enter");
    assert_eq!(caret_cell(&editor, cx), None);
    type_text(cx, "after");
    assert_eq!(source(&editor, cx), format!("{table}\n\nafter"));

    editor.update(cx, |state, cx| state.set_source(table, cx).unwrap());
    caret_at(&editor, cx, 2, 1);
    keys(cx, "ctrl-enter");
    assert_eq!(
        source(&editor, cx),
        "| h1 | h2 |\n| --- | --- |\n| a<br>b | cd |"
    );
    assert_eq!(caret_cell(&editor, cx), Some((1, 0)));
    assert_eq!(submits.get(), 1);
    let before_submit = source(&editor, cx);
    keys(cx, "enter");
    assert_eq!(submits.get(), 2);
    assert_eq!(source(&editor, cx), before_submit);
    keys(cx, "shift-enter");
    assert_eq!(caret_cell(&editor, cx), Some((2, 0)));
    keys(cx, "shift-enter");
    assert_eq!(caret_cell(&editor, cx), None);
    #[cfg(target_os = "macos")]
    {
        let before = source(&editor, cx);
        keys(cx, "cmd-enter");
        assert_eq!(submits.get(), 3);
        assert_eq!(source(&editor, cx), before);
    }

    // Readonly and marked input cannot submit, split or insert a cell break.
    editor.update(cx, |state, cx| state.set_readonly(true, cx));
    let before = submits.get();
    let readonly_source = source(&editor, cx);
    keys(cx, "enter shift-enter ctrl-enter");
    #[cfg(target_os = "macos")]
    keys(cx, "cmd-enter");
    assert_eq!(submits.get(), before);
    assert_eq!(source(&editor, cx), readonly_source);
    editor.update(cx, |state, cx| state.set_readonly(false, cx));

    editor.update(cx, |state, cx| state.set_source(table, cx).unwrap());
    caret_at(&editor, cx, 2, 1);
    cx.update(|window, cx| {
        editor.update(cx, |state, cx| {
            state.replace_and_mark_text_in_range(None, "雪", Some(0..1), window, cx);
        })
    });
    let marked_source = source(&editor, cx);
    let before = submits.get();
    keys(cx, "enter shift-enter ctrl-enter");
    #[cfg(target_os = "macos")]
    keys(cx, "cmd-enter");
    assert_eq!(submits.get(), before);
    assert_eq!(source(&editor, cx), marked_source);
    cx.update(|window, cx| editor.update(cx, |state, cx| state.unmark_text(window, cx)));
    keys(cx, "enter");
    assert_eq!(submits.get(), before + 1);

    // Standalone and modified-submit policies retain their old Enter/Shift
    // behavior; composer bindings must leave the dispatch context with them.
    for policy in [SubmitPolicy::Newline, SubmitPolicy::ModifiedEnter] {
        editor.update(cx, |state, cx| {
            state.set_source(table, cx).unwrap();
            state.set_submit_policy(policy);
            cx.notify();
        });
        caret_at(&editor, cx, 2, 1);
        keys(cx, "shift-enter");
        assert_eq!(
            source(&editor, cx),
            "| h1 | h2 |\n| --- | --- |\n| a<br>b | cd |"
        );
        #[cfg(target_os = "macos")]
        {
            let before = source(&editor, cx);
            keys(cx, "ctrl-enter");
            assert_eq!(source(&editor, cx), before);
        }
        keys(cx, "enter");
        assert_eq!(caret_cell(&editor, cx), Some((2, 0)));
        let before = submits.get();
        keys(cx, "M-enter");
        assert_eq!(
            submits.get(),
            before + usize::from(policy == SubmitPolicy::ModifiedEnter)
        );
    }
}

#[gpui::test]
fn instance_typography_rewraps_heading_and_retains_caret(cx: &mut TestAppContext) {
    struct TypographyEditor {
        state: Entity<BlockEditorState>,
        font_size: Pixels,
        foreground: gpui::Hsla,
    }
    impl Render for TypographyEditor {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("typography-scroll")
                .w(px(320.))
                .h(px(160.))
                .overflow_y_scroll()
                .track_scroll(&self.state.read(cx).scroll_handle().unwrap())
                .child(
                    BlockEditor::new(&self.state)
                        .text_size(self.font_size)
                        .text_color(self.foreground),
                )
        }
    }

    cx.update(|cx| {
        cx.set_http_client(gpui::http_client::FakeHttpClient::create(|_| async {
            Err(anyhow::anyhow!(
                "outbound requests forbidden in editor test"
            ))
        }));
        crate::init_for_tests(cx);
    });
    let heading = "heading words that wrap over several visual lines";
    let tail = (0..80)
        .map(|i| format!("\n\nparagraph {i} has words that wrap over several visual lines"))
        .collect::<String>();
    let doc = format!("# {heading}{tail}");
    let (root, cx) = cx.add_window_view(|window, cx| TypographyEditor {
        state: cx.new(|cx| BlockEditorState::new(window, cx).with_source(&doc)),
        font_size: px(16.),
        foreground: gpui::black(),
    });
    let editor = root.read_with(cx, |root, _| root.state.clone());
    cx.update(|window, cx| {
        let focus = editor.read(cx).focus_handle.clone();
        window.focus(&focus, cx);
    });
    caret_at(&editor, cx, 0, 0);
    keys(cx, "end");
    let original_line_end = editor.read_with(cx, |state, _| state.model().caret().unwrap().offset);
    let last = editor.read_with(cx, |state, _| state.model().document().leaves().count() - 1);
    let len = editor.read_with(cx, |state, _| {
        state
            .model()
            .document()
            .leaves()
            .last()
            .unwrap()
            .text()
            .unwrap()
            .len()
    });
    caret_at(&editor, cx, last, len);
    draw(cx);
    let visible = |cx: &VisualTestContext| {
        editor.read_with(cx, |state, _| {
            let caret = state
                .frame
                .borrow()
                .caret_bounds(state.model().caret().unwrap(), px(1.))
                .unwrap();
            state
                .scroll_handle()
                .unwrap()
                .bounds()
                .contains(&caret.center())
        })
    };
    assert!(visible(cx));

    // Only the native element's instance text size changes. Width and rem
    // remain fixed; no explicit caret-reveal request repairs the result.
    root.update(cx, |root, cx| {
        root.font_size = px(32.);
        cx.notify();
    });
    draw(cx);
    draw(cx);
    assert!(
        visible(cx),
        "instance typography retains the caret in its owner"
    );
    assert_eq!(source(&editor, cx), doc);

    // A user may inspect another part of the document without moving the
    // caret. Paint-only changes and subsequent reflow must not pull them back.
    let scroll = editor.read_with(cx, |state, _| state.scroll_handle().unwrap());
    scroll.set_offset(gpui::point(px(0.), px(0.)));
    draw(cx);
    draw(cx);
    assert!(!visible(cx));
    let inspected_offset = scroll.offset();
    let selection = editor.read_with(cx, |state, _| state.model().selection().clone());
    root.update(cx, |root, cx| {
        root.foreground = gpui::white();
        cx.notify();
    });
    draw(cx);
    draw(cx);
    assert_eq!(
        scroll.offset(),
        inspected_offset,
        "color must not reveal the caret"
    );
    assert!(!visible(cx));
    root.update(cx, |root, cx| {
        root.font_size = px(40.);
        cx.notify();
    });
    draw(cx);
    draw(cx);
    assert_eq!(
        scroll.offset(),
        inspected_offset,
        "reflow must preserve manual scrolling"
    );
    assert!(!visible(cx));
    assert_eq!(
        editor.read_with(cx, |state, _| state.model().selection().clone()),
        selection
    );
    assert_eq!(source(&editor, cx), doc);

    caret_at(&editor, cx, 0, 0);
    keys(cx, "end");
    let wrapped_line_end = editor.read_with(cx, |state, _| state.model().caret().unwrap().offset);
    assert!(
        wrapped_line_end < original_line_end,
        "End follows the rewrapped body-relative heading"
    );
    type_text(cx, "X");
    assert_eq!(
        source(&editor, cx),
        format!(
            "# {}X{}{tail}",
            &heading[..wrapped_line_end],
            &heading[wrapped_line_end..]
        )
    );
}

// ---- D17: copy and paste keep inline marks --------------------------------

fn select_in(
    editor: &Entity<BlockEditorState>,
    cx: &mut VisualTestContext,
    from: (usize, usize),
    to: (usize, usize),
) {
    editor.update(cx, |e, cx| {
        let leaves: Vec<_> = e.model().document().leaves().map(|l| l.id()).collect();
        e.set_selection(
            BlockSelection::Text {
                anchor: BlockPosition::new(leaves[from.0], from.1),
                head: BlockPosition::new(
                    leaves[to.0],
                    to.1.min(e.model.doc.leaf_len(leaves[to.0]).unwrap()),
                ),
            },
            cx,
        )
        .unwrap();
    });
}

fn clipboard_text(cx: &mut VisualTestContext) -> String {
    cx.read_from_clipboard().and_then(|c| c.text()).unwrap()
}

/// Copy `from..to` of `doc`, then paste at the end of the document's last
/// leaf (a "T" paragraph appended to `doc`). Returns (clipboard, source).
fn copy_paste(
    cx: &mut TestAppContext,
    doc: &str,
    from: (usize, usize),
    to: (usize, usize),
) -> (String, String) {
    let (editor, cx) = open(cx, &format!("{doc}\n\nT"));
    select_in(&editor, cx, from, to);
    keys(cx, "M-c");
    let clip = clipboard_text(cx);
    let last = editor.read_with(cx, |e, _| e.model().document().leaves().count() - 1);
    caret_at(&editor, cx, last, 1);
    keys(cx, "M-v");
    (clip, source(&editor, cx))
}

#[gpui::test]
fn d17_whole_leaf_round_trips_each_mark(cx: &mut TestAppContext) {
    for md in [
        "Hello `testing` world",
        "a **bold** b",
        "an *it* x",
        "a ~~gone~~ b",
        "see [docs](https://x.dev \"T\") now",
        "***both*** end",
        "**bold and *nested* text**",
        "x `a*b` y **c_d** z",
        "<u>under</u> and <mark>hi</mark>",
    ] {
        let (editor, cx2) = open(cx, &format!("{md}\n\nT"));
        select_in(&editor, cx2, (0, 0), (0, usize::MAX));
        keys(cx2, "M-c");
        caret_at(&editor, cx2, 1, 1);
        keys(cx2, "M-v");
        // The pasted copy has exactly the marks of the original leaf.
        let (orig, pasted) = editor.read_with(cx2, |e, _| {
            let leaves = e.model.doc.leaves();
            let inline = |i: usize| e.model.doc.inline(leaves[i]).unwrap().clone();
            let pasted = inline(1);
            (inline(0), pasted.slice(1..pasted.len()))
        });
        assert_eq!(pasted, orig, "{md:?}");
    }
}

#[gpui::test]
fn d17_inline_code_copy_and_paste_keeps_backticks(cx: &mut TestAppContext) {
    let (clip, src) = copy_paste(cx, "Hello `testing` world", (0, 0), (0, 19));
    assert_eq!(clip, "Hello `testing` world");
    assert_eq!(src, "Hello `testing` world\n\nTHello `testing` world");
}

#[gpui::test]
fn d17_partial_selections_have_balanced_markers(cx: &mut TestAppContext) {
    // Starts and ends inside a code span.
    let (clip, src) = copy_paste(cx, "Hello `testing` world", (0, 9), (0, 16));
    assert_eq!(clip, "`ting` wo");
    assert!(src.ends_with("\n\nT`ting` wo"), "{src:?}");
    // One word out of a bold run.
    let (clip, src) = copy_paste(cx, "a **bold phrase here** b", (0, 7), (0, 13));
    assert_eq!(clip, "**phrase**");
    assert!(src.ends_with("\n\nT**phrase**"), "{src:?}");
    // Starting mid-bold, ending in plain text after it.
    let (clip, _) = copy_paste(cx, "**bold** and more", (0, 2), (0, 9));
    assert_eq!(clip, "**ld** and ");
    // Italic partly, strikethrough partly, link partly.
    let (clip, _) = copy_paste(cx, "x *italic text* y", (0, 4), (0, 10));
    assert_eq!(clip, "*alic t*");
    let (clip, _) = copy_paste(cx, "x ~~struck out~~ y", (0, 4), (0, 9));
    assert_eq!(clip, "~~ruck~~ ");
    let (clip, src) = copy_paste(cx, "go [the docs](https://x.dev) ok", (0, 7), (0, 9));
    assert_eq!(clip, "[do](https://x.dev)");
    assert!(src.ends_with("\n\nT[do](https://x.dev)"), "{src:?}");
    // Nested bold-italic cut in the middle.
    let (clip, _) = copy_paste(cx, "***both marks***", (0, 1), (0, 6));
    assert!(
        clip.contains("oth m") && clip.starts_with(['*', '_']),
        "{clip:?}"
    );
    // Whitespace at the cut edges stays outside the markers.
    let (clip, _) = copy_paste(cx, "a **bold** b", (0, 1), (0, 6));
    assert_eq!(clip, " **bold**");
}

// ---- D18: a multi-block copy is Markdown and pastes back as blocks --------

const MIX: &str = "# Title\n\nA **bold** para with `code`.\n\n- one\n- [ ] task\n  - nested\n\n1. first\n2. second\n\n> quoted *text*\n\n```rust\nfn main() {}\n```\n\n| a | b |\n| --- | --- |\n| 1 | **2** |";

fn leaf_count(editor: &Entity<BlockEditorState>, cx: &VisualTestContext) -> usize {
    editor.read_with(cx, |e, _| e.model().document().leaves().count())
}

fn copy_tag(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|c| c.metadata().cloned())
}

/// The document ends in a paragraph "T"; make it an empty paragraph with the
/// caret in it.
fn empty_last_paragraph(editor: &Entity<BlockEditorState>, cx: &mut VisualTestContext) {
    let last = leaf_count(editor, cx) - 1;
    caret_at(editor, cx, last, 1);
    keys(cx, "backspace");
}

/// Copy `from..to` of `doc` and paste it into an empty paragraph after it.
fn copy_blocks_paste(
    cx: &mut TestAppContext,
    doc: &str,
    from: (usize, usize),
    to: (usize, usize),
) -> (String, String) {
    let (editor, cx) = open(cx, &format!("{doc}\n\nT"));
    select_in(&editor, cx, from, to);
    keys(cx, "M-c");
    let clip = clipboard_text(cx);
    empty_last_paragraph(&editor, cx);
    keys(cx, "M-v");
    (clip, source(&editor, cx))
}

#[gpui::test]
fn d18_multi_block_selection_copies_markdown_and_merges_into_a_paragraph(cx: &mut TestAppContext) {
    let (clip, src) = copy_paste(cx, "**a** one\n\n# `h` two\n\n*b* three", (0, 0), (2, 7));
    assert_eq!(clip, "**a** one\n\n# `h` two\n\n*b* three");
    // The first block is a plain paragraph: it merges into "T"; the heading
    // is inserted as a block; the last paragraph merges into the right half.
    assert!(
        src.ends_with("\n\nT**a** one\n\n# `h` two\n\n*b* three"),
        "{src:?}"
    );
}

#[gpui::test]
fn d18_the_copy_is_tagged_as_our_own_block_markdown(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "one\n\ntwo");
    select_in(&editor, cx, (0, 0), (1, 3));
    keys(cx, "M-c");
    assert_eq!(
        copy_tag(cx).as_deref(),
        Some("gpui-kit/block-editor/blocks-markdown/v1")
    );
    // Inside one block it is still the inline copy.
    select_in(&editor, cx, (0, 0), (0, 2));
    keys(cx, "M-c");
    assert_eq!(
        copy_tag(cx).as_deref(),
        Some("gpui-kit/block-editor/inline-markdown/v1")
    );
}

#[gpui::test]
fn d18_select_all_copy_of_every_block_kind_round_trips(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &format!("{MIX}\n\nT"));
    let leaves = leaf_count(&editor, cx) - 1;
    let canonical = MIX.to_string();
    select_in(&editor, cx, (0, 0), (leaves - 1, usize::MAX));
    keys(cx, "M-c");
    assert_eq!(clipboard_text(cx), canonical);
    empty_last_paragraph(&editor, cx);
    let before = source(&editor, cx);
    keys(cx, "M-v");
    let pasted = source(&editor, cx);
    assert_eq!(pasted, format!("{canonical}\n\n{canonical}"));
    assert_eq!(leaf_count(&editor, cx), leaves * 2);
    // One undo step removes the whole paste.
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), before);
    keys(cx, "M-shift-z");
    assert_eq!(source(&editor, cx), pasted);
}

#[gpui::test]
fn d18_partial_first_and_last_blocks_are_cut_with_balanced_marks(cx: &mut TestAppContext) {
    let doc = "# Title\n\nfirst para\n\n- one\n- two\n\n> quoted text";
    let (clip, src) = copy_blocks_paste(cx, doc, (0, 2), (4, 6));
    assert_eq!(clip, "# tle\n\nfirst para\n\n- one\n- two\n\n> quoted");
    assert_eq!(
        src,
        format!("{doc}\n\n# tle\n\nfirst para\n\n- one\n- two\n\n> quoted")
    );
    // Marks are closed at both cut edges.
    let (clip, _) = copy_blocks_paste(cx, "a **bold one** b\n\nx *it alic* y", (0, 4), (1, 7));
    assert_eq!(clip, "**ld one** b\n\nx *it al*");
}

#[gpui::test]
fn d18_a_cut_that_ends_exactly_at_a_block_edge_drops_the_empty_part(cx: &mut TestAppContext) {
    // From the end of the first paragraph into the second.
    let (clip, _) = copy_blocks_paste(cx, "one\n\ntwo three", (0, 3), (1, 3));
    assert_eq!(clip, "two");
    // To the start of the second paragraph.
    let (clip, _) = copy_blocks_paste(cx, "one two\n\nthree", (0, 4), (1, 0));
    assert_eq!(clip, "two");
}

#[gpui::test]
fn d18_nested_lists_and_selections_starting_mid_list(cx: &mut TestAppContext) {
    let doc = "- a\n  - b\n  - c\n- d";
    // Leaves: a, b, c, d. The whole list keeps its nesting.
    let (clip, src) = copy_blocks_paste(cx, doc, (0, 0), (3, 1));
    assert_eq!(clip, doc);
    // The empty paragraph the paste replaced sat between two lists, which
    // then join into one.
    assert_eq!(src, format!("{doc}\n{doc}"));
    // Starting inside the nested list: "a" was not selected, so the nested
    // items are lifted out rather than copied as an empty item.
    let (clip, _) = copy_blocks_paste(cx, doc, (1, 0), (3, 1));
    assert_eq!(clip, "- b\n- c\n- d");
    // Starting mid-item keeps the item and cuts its text.
    let (clip, _) = copy_blocks_paste(cx, doc, (1, 0), (2, 0));
    assert_eq!(clip, "- b");
}

#[gpui::test]
fn d18_task_items_keep_their_state(cx: &mut TestAppContext) {
    let doc = "- [ ] one\n- [x] two\n\nafter";
    let (clip, src) = copy_blocks_paste(cx, doc, (0, 0), (2, 5));
    assert_eq!(clip, doc);
    assert_eq!(src, format!("{doc}\n\n{doc}"));
    // Cut mid-item: the checkbox stays with the item.
    let (clip, _) = copy_blocks_paste(cx, doc, (1, 1), (2, 2));
    assert_eq!(clip, "- [x] wo\n\naf");
}

#[gpui::test]
fn d18_a_table_the_selection_touches_is_copied_whole(cx: &mut TestAppContext) {
    let doc = "intro\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n\noutro";
    // Leaves: intro, a, b, 1, 2, outro. Ends inside the first cell.
    let (clip, _) = copy_blocks_paste(cx, doc, (0, 2), (1, 1));
    assert_eq!(clip, "tro\n\n| a | b |\n| --- | --- |\n| 1 | 2 |");
    // Starts in a cell of the table.
    let (clip, _) = copy_blocks_paste(cx, doc, (4, 0), (5, 3));
    assert_eq!(clip, "| a | b |\n| --- | --- |\n| 1 | 2 |\n\nout");
}

#[gpui::test]
fn d18_pasting_blocks_mid_paragraph_splits_it(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "x\n\n- l\n\nz\n\nhello world");
    select_in(&editor, cx, (0, 0), (2, 1));
    keys(cx, "M-c");
    let last = leaf_count(&editor, cx) - 1;
    caret_at(&editor, cx, last, 5);
    keys(cx, "M-v");
    assert_eq!(
        source(&editor, cx),
        "x\n\n- l\n\nz\n\nhellox\n\n- l\n\nz world"
    );
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "x\n\n- l\n\nz\n\nhello world");
}

#[gpui::test]
fn d18_paste_into_an_empty_paragraph_inserts_blocks_without_a_stray_one(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "# H\n\n- item\n\n");
    select_in(&editor, cx, (0, 0), (1, 4));
    keys(cx, "M-c");
    keys(cx, "M-end");
    keys(cx, "M-v");
    assert_eq!(
        source(&editor, cx).trim_end(),
        "# H\n\n- item\n\n# H\n\n- item"
    );
}

#[gpui::test]
fn d18_paste_plain_stays_literal_and_external_text_is_conservative(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "# Title\n\n- one\n\nT");
    select_in(&editor, cx, (0, 0), (1, 3));
    keys(cx, "M-c");
    assert_eq!(clipboard_text(cx), "# Title\n\n- one");
    let last = leaf_count(&editor, cx) - 1;
    caret_at(&editor, cx, last, 1);
    keys(cx, "M-shift-v");
    // Raw characters: no heading, no list.
    let src = source(&editor, cx);
    assert!(src.contains("T# Title"), "{src:?}");
    assert!(src.ends_with("\\- one"), "{src:?}");
    assert!(!src[8..].contains("\n# Title"), "{src:?}");
    // The same text without our tag is the conservative import: multi-block
    // Markdown becomes blocks, a single line stays text.
    cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("# x".into())));
    caret_at(&editor, cx, 0, 0);
    keys(cx, "M-v");
    // (Inside the heading "Title" the single line is inserted literally.)
    assert!(
        source(&editor, cx).starts_with("# \\# xTitle"),
        "{:?}",
        source(&editor, cx)
    );
}

#[gpui::test]
fn d17_paste_plain_stays_literal_and_external_text_is_conservative(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "**bold** x\n\nT");
    select_in(&editor, cx, (0, 0), (0, 4));
    keys(cx, "M-c");
    assert_eq!(clipboard_text(cx), "**bold**");
    caret_at(&editor, cx, 1, 1);
    keys(cx, "M-shift-v");
    // Raw characters, no marks.
    assert_eq!(source(&editor, cx), "**bold** x\n\nT\\*\\*bold\\*\\*");
    // External plain text (no tag) is not parsed as inline Markdown.
    cx.update(|_, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("2*3*4 and **x**".into()))
    });
    caret_at(&editor, cx, 1, 0);
    keys(cx, "M-v");
    assert_eq!(
        source(&editor, cx),
        "**bold** x\n\n2\\*3\\*4 and \\*\\*x\\*\\*T\\*\\*bold\\*\\*"
    );
    // The same text, tagged as our own copy, is parsed.
    cx.update(|_, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string_with_metadata(
            "**y**".into(),
            "gpui-kit/block-editor/inline-markdown/v1".into(),
        ))
    });
    caret_at(&editor, cx, 0, 6);
    keys(cx, "M-v");
    assert!(
        source(&editor, cx).starts_with("**bold** x**y**"),
        "{}",
        source(&editor, cx)
    );
}

#[gpui::test]
fn d17_own_copy_of_special_characters_pastes_literally_and_undoes_once(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "2\\*3\\*4 and snake\\_case # \\[x\\]\n\nT");
    select_in(&editor, cx, (0, 0), (0, usize::MAX));
    keys(cx, "M-c");
    caret_at(&editor, cx, 1, 1);
    keys(cx, "M-v");
    let leaf_text = editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().nth(1).unwrap().id();
        e.model.doc.leaf_text(id).unwrap().to_string()
    });
    assert_eq!(leaf_text, "T2*3*4 and snake_case # [x]");
    keys(cx, "M-z");
    // An intraword underscore needs no escape, so it is written without one.
    assert_eq!(
        source(&editor, cx),
        "2\\*3\\*4 and snake_case # \\[x\\]\n\nT"
    );
}

#[gpui::test]
fn d17_table_cell_copy_still_copies_structure(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "| **x** | y |\n| --- | --- |\n| `1` | 2 |");
    let from = leaf_point(&editor, cx, 0, 0);
    let to = leaf_point(&editor, cx, 3, 1);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    keys(cx, "M-c");
    assert_eq!(
        clipboard_text(cx),
        "| **x** | y |\n| --- | --- |\n| `1` | 2 |"
    );
    // Marks inside a single cell's text survive a copy/paste too.
    let (editor, cx) = open(cx, "| **x** y | z |\n| --- | --- |\n| a | b |");
    select_in(&editor, cx, (0, 0), (0, 3));
    keys(cx, "M-c");
    assert_eq!(clipboard_text(cx), "**x** y");
    caret_at(&editor, cx, 3, 1);
    keys(cx, "M-v");
    assert_eq!(
        source(&editor, cx),
        "| **x** y | z |\n| --- | --- |\n| a | b**x** y |"
    );
}

#[gpui::test]
fn d17_host_policy_keeps_the_own_copy_flag_across_apply_paste(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "`c` d\n\nT");
    let pending = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = pending.clone();
    let _sub = cx.update(|_, cx| {
        cx.subscribe(&editor, move |_, event: &crate::BlockEditorEvent, _| {
            if let crate::BlockEditorEvent::PasteRequested { request, item } = event {
                sink.borrow_mut().push((request.clone(), item.clone()));
            }
        })
    });
    editor.update(cx, |s, _| {
        s.set_clipboard_policy(crate::ClipboardPolicy::Host)
    });
    select_in(&editor, cx, (0, 0), (0, 1));
    keys(cx, "M-c");
    caret_at(&editor, cx, 1, 1);
    keys(cx, "M-v");
    let (request, item) = pending.borrow_mut().pop().unwrap();
    editor.update(cx, |s, cx| {
        assert!(s.apply_paste(&request, item.text().as_deref(), cx))
    });
    assert_eq!(source(&editor, cx), "`c` d\n\nT`c`");
}

/// The caret is the input's one-pixel line (main #3515), snapped to whole
/// device pixels like the input caret.
#[gpui::test]
fn caret_is_the_shared_one_pixel_line(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "hello");
    caret_at(&editor, cx, 0, 2);
    let width = editor.read_with(cx, |e, _| e.style.caret_width());
    assert_eq!(width, px(1.));
    let b = editor.read_with(cx, |e, _| {
        let c = e.model().caret().unwrap();
        e.frame
            .borrow()
            .caret_bounds(c, e.style.caret_width())
            .unwrap()
    });
    assert_eq!(b.size.width, px(1.));
    for scale in [1.0_f32, 1.5, 2.0] {
        let s = crate::support::snap_caret_to_device_pixels(
            gpui::Bounds::new(gpui::point(px(10.3), px(4.)), gpui::size(px(1.), px(18.))),
            scale,
        );
        let device = |p: gpui::Pixels| f32::from(p) * scale;
        assert!(
            (device(s.origin.x) - device(s.origin.x).round()).abs() < 1e-3,
            "{scale}"
        );
        assert!(device(s.size.width) >= 1.0 - 1e-3, "{scale}");
    }
}

struct Tall(Entity<BlockEditorState>);

impl Render for Tall {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("scroll")
            .w(px(600.))
            .h(px(800.))
            .overflow_y_scroll()
            .child(BlockEditor::new(&self.0).min_h(px(500.)).p_4())
    }
}

#[gpui::test]
fn clicking_below_the_text_focuses_and_puts_the_caret_at_the_end(cx: &mut TestAppContext) {
    cx.update(crate::init_for_tests);
    let (root, cx) = cx.add_window_view(|window, cx| {
        Tall(cx.new(|cx| BlockEditorState::new(window, cx).with_source("# Hello\n\nType here.")))
    });
    let editor = root.read_with(cx, |root, _| root.0.clone());
    draw(cx);
    // Well below the last line, inside the editor's own minimum height.
    let at = gpui::point(px(120.), px(400.));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    draw(cx);
    type_text(cx, "!");
    assert_eq!(source(&editor, cx), "# Hello\n\nType here.!");
}

#[gpui::test]
fn d18_paste_ending_in_a_paragraph_into_an_empty_paragraph_leaves_no_stray(
    cx: &mut TestAppContext,
) {
    let (editor, cx) = open(cx, "# H\n\ntail\n\nT");
    select_in(&editor, cx, (0, 0), (1, 4));
    keys(cx, "M-c");
    empty_last_paragraph(&editor, cx);
    keys(cx, "M-v");
    assert_eq!(source(&editor, cx), "# H\n\ntail\n\n# H\n\ntail");
}

// ---- D19: getting out of a heading -------------------------------------------

fn leaf_kinds(editor: &Entity<BlockEditorState>, cx: &VisualTestContext) -> Vec<String> {
    editor.read_with(cx, |e, _| {
        e.model()
            .document()
            .leaves()
            .map(|l| format!("{:?}", l.kind()))
            .collect()
    })
}

#[gpui::test]
fn d19_backspace_at_heading_start_makes_a_paragraph_with_undo(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "intro\n\n## Title");
    caret_at(&editor, cx, 1, 0);
    keys(cx, "backspace");
    assert_eq!(source(&editor, cx), "intro\n\nTitle");
    // Not a join: the paragraph stays separate and the caret stays put.
    assert_eq!(
        caret_text_and_kind(&editor, cx),
        ("Title".to_string(), Some(BlockKind::Paragraph))
    );
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "intro\n\n## Title");
    keys(cx, "M-shift-z");
    assert_eq!(source(&editor, cx), "intro\n\nTitle");
    // A second Backspace is now an ordinary join.
    keys(cx, "backspace");
    assert_eq!(source(&editor, cx), "introTitle");
}

#[gpui::test]
fn d19_backspace_in_the_first_block_heading_keeps_marks(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "# Hello **bold** and *it* `c`\n\nnext");
    caret_at(&editor, cx, 0, 0);
    keys(cx, "backspace");
    assert_eq!(source(&editor, cx), "Hello **bold** and *it* `c`\n\nnext");
    type_text(cx, "Z");
    assert_eq!(source(&editor, cx), "ZHello **bold** and *it* `c`\n\nnext");
    keys(cx, "M-z M-z");
    assert_eq!(source(&editor, cx), "# Hello **bold** and *it* `c`\n\nnext");
}

#[gpui::test]
fn d19_backspace_at_heading_start_after_a_table_keeps_the_table(cx: &mut TestAppContext) {
    let table = "| a | b |\n| --- | --- |\n| 1 | 2 |";
    let (editor, cx) = open(cx, &format!("{table}\n\n# H"));
    let last = editor.read_with(cx, |e, _| e.model().document().leaves().count() - 1);
    caret_at(&editor, cx, last, 0);
    keys(cx, "backspace");
    assert_eq!(source(&editor, cx), format!("{table}\n\nH"));
    // The table was neither selected nor deleted; the caret stays in the text.
    assert_eq!(
        caret_text_and_kind(&editor, cx),
        ("H".to_string(), Some(BlockKind::Paragraph))
    );
}

#[gpui::test]
fn d19_backspace_at_heading_start_inside_a_quote(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "> # H\n>\n> text");
    caret_at(&editor, cx, 0, 0);
    keys(cx, "backspace");
    assert_eq!(source(&editor, cx), "> H\n>\n> text");
}

#[gpui::test]
fn d19_backspace_mid_heading_and_other_blocks_are_unchanged(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "## Title\n\ntext");
    caret_at(&editor, cx, 0, 3);
    keys(cx, "backspace");
    assert_eq!(source(&editor, cx), "## Tile\n\ntext");
    // A paragraph at the start of the document: nothing happens.
    caret_at(&editor, cx, 1, 0);
    keys(cx, "backspace");
    assert_eq!(source(&editor, cx), "## Tiletext");
    let (editor, cx) = open(cx, "plain");
    caret_at(&editor, cx, 0, 0);
    keys(cx, "backspace");
    assert_eq!(source(&editor, cx), "plain");
    // A selection starting in a heading is an ordinary range delete.
    let (editor, cx) = open(cx, "# Head\n\nbody");
    select_in(&editor, cx, (0, 0), (0, 2));
    keys(cx, "backspace");
    assert_eq!(source(&editor, cx), "# ad\n\nbody");
}

#[gpui::test]
fn d19_enter_in_an_empty_heading_makes_a_paragraph(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "");
    type_text(cx, "## ");
    assert_eq!(
        caret_text_and_kind(&editor, cx),
        (String::new(), Some(BlockKind::Heading { level: 2 }))
    );
    keys(cx, "enter");
    assert_eq!(
        caret_text_and_kind(&editor, cx),
        (String::new(), Some(BlockKind::Paragraph))
    );
    assert_eq!(leaf_kinds(&editor, cx).len(), 1);
    type_text(cx, "x");
    assert_eq!(source(&editor, cx), "x");
    // Undo restores the empty heading in one step.
    keys(cx, "M-z M-z");
    assert_eq!(
        caret_text_and_kind(&editor, cx),
        (String::new(), Some(BlockKind::Heading { level: 2 }))
    );
}

#[gpui::test]
fn d19_enter_in_an_empty_heading_between_blocks(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "a\n\n# \n\nb");
    let kinds = leaf_kinds(&editor, cx);
    assert_eq!(kinds.len(), 3, "{kinds:?}");
    caret_at(&editor, cx, 1, 0);
    keys(cx, "enter");
    let kinds = leaf_kinds(&editor, cx);
    assert_eq!(kinds.len(), 3, "{kinds:?}");
    assert_eq!(
        caret_text_and_kind(&editor, cx),
        (String::new(), Some(BlockKind::Paragraph))
    );
}

#[gpui::test]
fn d19_enter_in_a_non_empty_heading_is_unchanged(cx: &mut TestAppContext) {
    // End of a heading: a paragraph below.
    let (editor, cx) = open(cx, "# Title");
    caret_at(&editor, cx, 0, 5);
    keys(cx, "enter");
    assert_eq!(
        caret_text_and_kind(&editor, cx),
        (String::new(), Some(BlockKind::Paragraph))
    );
    type_text(cx, "body");
    assert_eq!(source(&editor, cx), "# Title\n\nbody");
    // Mid-heading: the tail becomes the next block, as before.
    let (editor, cx) = open(cx, "# Title");
    caret_at(&editor, cx, 0, 2);
    keys(cx, "enter");
    assert_eq!(source(&editor, cx).matches("Ti").count(), 1);
    assert_eq!(leaf_kinds(&editor, cx).len(), 2);
    // Start of a non-empty heading: an empty block above, heading stays.
    let (editor, cx) = open(cx, "# Title");
    caret_at(&editor, cx, 0, 0);
    keys(cx, "enter");
    assert_eq!(leaf_kinds(&editor, cx).len(), 2);
    assert!(
        source(&editor, cx).ends_with("# Title"),
        "{}",
        source(&editor, cx)
    );
}

#[gpui::test]
fn d19_normal_text_shortcut_through_the_key_path(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "# One *x*\n\n### Two\n\nthree");
    caret_at(&editor, cx, 0, 3);
    keys(cx, "M-alt-0");
    assert_eq!(source(&editor, cx), "One *x*\n\n### Two\n\nthree");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "# One *x*\n\n### Two\n\nthree");
    // On a paragraph: nothing to do, and no undo step is added.
    caret_at(&editor, cx, 2, 1);
    keys(cx, "M-alt-0");
    assert_eq!(source(&editor, cx), "# One *x*\n\n### Two\n\nthree");
    // Each block of a selection becomes a paragraph, in one undo step.
    select_in(&editor, cx, (0, 1), (2, 2));
    keys(cx, "M-alt-0");
    assert_eq!(source(&editor, cx), "One *x*\n\nTwo\n\nthree");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "# One *x*\n\n### Two\n\nthree");
}

#[gpui::test]
fn notion_turn_into_keys_through_the_key_path(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "one\n\ntwo");
    caret_at(&editor, cx, 0, 1);
    for (key, want) in [
        ("M-alt-1", "# one\n\ntwo"),
        ("M-alt-2", "## one\n\ntwo"),
        ("M-alt-3", "### one\n\ntwo"),
        ("M-alt-0", "one\n\ntwo"),
        ("M-alt-4", "- [ ] one\n\ntwo"),
        // Again: the to-do's box comes off, as the slash menu's To-do list does.
        ("M-alt-4", "- one\n\ntwo"),
        ("M-alt-5", "one\n\ntwo"),
        ("M-alt-5", "- one\n\ntwo"),
        ("M-alt-5", "one\n\ntwo"),
        ("M-alt-6", "1. one\n\ntwo"),
        ("M-alt-6", "one\n\ntwo"),
        ("M-alt-8", "```\none\n```\n\ntwo"),
    ] {
        keys(cx, key);
        assert_eq!(source(&editor, cx), want, "after {key}");
    }
    // Each key is one undo step.
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "one\n\ntwo");
    // A toggle wraps the block: its summary.
    caret_at(&editor, cx, 1, 1);
    keys(cx, "M-alt-7");
    assert!(
        source(&editor, cx).contains("<summary>two</summary>"),
        "{}",
        source(&editor, cx)
    );
}

#[gpui::test]
fn notion_mark_keys_through_the_key_path(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "one two");
    select_in(&editor, cx, (0, 0), (0, 3));
    keys(cx, "M-u");
    assert_eq!(source(&editor, cx), "<u>one</u> two");
    keys(cx, "M-shift-s");
    assert_eq!(source(&editor, cx), "<u>~~one~~</u> two");
    keys(cx, "M-u");
    keys(cx, "M-shift-s");
    assert_eq!(source(&editor, cx), "one two");
}

#[gpui::test]
fn d19_normal_text_command_matches_the_shortcut(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "- ## in a list\n\n> ## quoted");
    select_in(&editor, cx, (0, 0), (1, 3));
    editor.update(cx, |e, cx| {
        e.run(crate::EditorCommand::SetBlockKind(BlockKind::Paragraph), cx)
            .unwrap();
    });
    assert_eq!(source(&editor, cx), "- in a list\n\n> quoted");
}

fn heading_src(level: usize, text: &str) -> String {
    format!("{} {text}", "#".repeat(level))
}

#[gpui::test]
fn d19_all_levels_backspace_at_start_and_when_emptied(cx: &mut TestAppContext) {
    for level in 1..=6u8 {
        let l = level as usize;
        // (a) Backspace at offset 0 of a non-empty heading.
        let (editor, cx) = open(cx, &format!("{}\n\nafter", heading_src(l, "Title")));
        caret_at(&editor, cx, 0, 0);
        keys(cx, "backspace");
        assert_eq!(source(&editor, cx), "Title\n\nafter", "level {level}");
        keys(cx, "M-z");
        assert_eq!(
            source(&editor, cx),
            format!("{}\n\nafter", heading_src(l, "Title"))
        );

        // (b) One character left: Backspace empties it into a paragraph, one undo step.
        let (editor, cx) = open(cx, &format!("{}\n\nafter", heading_src(l, "X")));
        caret_at(&editor, cx, 0, 1);
        keys(cx, "backspace");
        assert_eq!(
            caret_text_and_kind(&editor, cx),
            (String::new(), Some(BlockKind::Paragraph)),
            "level {level}"
        );
        keys(cx, "M-z");
        assert_eq!(
            caret_text_and_kind(&editor, cx),
            ("X".to_string(), Some(BlockKind::Heading { level })),
            "level {level}"
        );

        // Delete (forward) that empties it, and a selection delete, do the same.
        let (editor, cx) = open(cx, &format!("{}\n\nafter", heading_src(l, "X")));
        caret_at(&editor, cx, 0, 0);
        keys(cx, "backspace");
        // (offset 0 with text: paragraph with "X"; now Delete the char.)
        keys(cx, "delete");
        assert_eq!(
            caret_text_and_kind(&editor, cx),
            (String::new(), Some(BlockKind::Paragraph))
        );
        let (editor, cx) = open(cx, &format!("{}\n\nafter", heading_src(l, "Word")));
        caret_at(&editor, cx, 0, 0);
        keys(cx, "delete delete delete");
        assert_eq!(
            caret_text_and_kind(&editor, cx),
            ("d".to_string(), Some(BlockKind::Heading { level })),
            "level {level}"
        );
        keys(cx, "delete");
        assert_eq!(
            caret_text_and_kind(&editor, cx),
            (String::new(), Some(BlockKind::Paragraph)),
            "level {level}"
        );
        let (editor, cx) = open(cx, &format!("{}\n\nafter", heading_src(l, "Word")));
        select_in(&editor, cx, (0, 0), (0, 4));
        keys(cx, "backspace");
        assert_eq!(
            caret_text_and_kind(&editor, cx),
            (String::new(), Some(BlockKind::Paragraph)),
            "level {level}"
        );
        keys(cx, "M-z");
        assert_eq!(
            source(&editor, cx),
            format!("{}\n\nafter", heading_src(l, "Word"))
        );

        // (c) Enter in an empty heading, all levels, typed through the rule.
        let (editor, cx) = open(cx, "");
        type_text(cx, &format!("{} ", "#".repeat(l)));
        assert_eq!(
            caret_text_and_kind(&editor, cx),
            (String::new(), Some(BlockKind::Heading { level }))
        );
        keys(cx, "enter");
        assert_eq!(
            caret_text_and_kind(&editor, cx),
            (String::new(), Some(BlockKind::Paragraph)),
            "level {level}"
        );
        assert_eq!(leaf_kinds(&editor, cx).len(), 1);
    }
}

#[gpui::test]
fn d19_typing_a_heading_then_backspacing_through_exits_heading_mode(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "");
    type_text(cx, "# ");
    type_text(cx, "Hi");
    keys(cx, "backspace");
    assert_eq!(
        caret_text_and_kind(&editor, cx),
        ("H".to_string(), Some(BlockKind::Heading { level: 1 }))
    );
    keys(cx, "backspace");
    assert_eq!(
        caret_text_and_kind(&editor, cx),
        (String::new(), Some(BlockKind::Paragraph))
    );
    type_text(cx, "plain");
    assert_eq!(source(&editor, cx), "plain");
    // A run of Backspaces is one undo step (as ever), and it also restores
    // the heading level: the level change is part of the emptying edit.
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "# Hi");
}

// ---- D20: table shortcuts, grips and menu ----------------------------------

const TBL: &str = "| a | b |\n| --- | --- |\n| 1 | 2 |";

#[gpui::test]
fn d20_table_shortcuts_through_the_key_path(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &format!("intro\n\n{TBL}"));
    caret_at(&editor, cx, 3, 0); // "1"
    keys(cx, "M-alt-right");
    let right = "| a |  | b |\n| --- | --- | --- |\n| 1 |  | 2 |";
    assert_eq!(source(&editor, cx), format!("intro\n\n{right}"));
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), format!("intro\n\n{TBL}"));
    keys(cx, "M-shift-z");
    assert_eq!(source(&editor, cx), format!("intro\n\n{right}"));
    keys(cx, "M-z");
    caret_at(&editor, cx, 3, 0);
    keys(cx, "M-alt-left");
    assert_eq!(
        source(&editor, cx),
        "intro\n\n|  | a | b |\n| --- | --- | --- |\n|  | 1 | 2 |"
    );
    keys(cx, "M-z");
    caret_at(&editor, cx, 3, 0);
    keys(cx, "M-alt-up");
    assert_eq!(
        source(&editor, cx),
        "intro\n\n| a | b |\n| --- | --- |\n|  |  |\n| 1 | 2 |"
    );
    keys(cx, "M-z");
    caret_at(&editor, cx, 3, 0);
    keys(cx, "M-alt-down");
    assert_eq!(source(&editor, cx), format!("intro\n\n{TBL}\n|  |  |"));
    // Delete: a body row goes; the caret moves to a neighbouring row.
    keys(cx, "M-alt-backspace");
    assert_eq!(source(&editor, cx), format!("intro\n\n{TBL}"));
    caret_at(&editor, cx, 3, 0);
    keys(cx, "M-alt-backspace");
    assert_eq!(source(&editor, cx), "intro\n\n| a | b |\n| --- | --- |");
    // In the header row it does nothing.
    keys(cx, "M-alt-backspace");
    assert_eq!(source(&editor, cx), "intro\n\n| a | b |\n| --- | --- |");
    keys(cx, "M-z");
    // A whole column selected: the column goes.
    let table = editor.read_with(cx, |e, _| e.frame.borrow().tables[0].0);
    editor.update(cx, |e, _| {
        e.model
            .select_table_line(table, crate::TableLine::Column(0))
            .unwrap();
    });
    keys(cx, "M-alt-backspace");
    assert_eq!(source(&editor, cx), "intro\n\n| b |\n| --- |\n| 2 |");
    // Outside a table the keys do nothing to the document.
    caret_at(&editor, cx, 0, 2);
    keys(cx, "M-alt-left M-alt-up M-alt-backspace");
    assert_eq!(source(&editor, cx), "intro\n\n| b |\n| --- |\n| 2 |");
}

#[gpui::test]
fn d20_grips_show_on_hover_and_a_click_opens_the_menu(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, &format!("intro\n\n{TBL}\n\nafter"));
    let (table, b) = editor.read_with(cx, |e, _| e.frame.borrow().tables[0]);
    // Away from the table: no grips.
    cx.simulate_mouse_move(
        gpui::point(b.left() + px(4.), b.top() - px(60.)),
        None,
        Default::default(),
    );
    draw(cx);
    assert!(editor.read_with(cx, |e, _| e.table_hover.is_empty()));
    // Over the second column of the body row: its column and row grips.
    let over = gpui::point(b.right() - px(4.), b.bottom() - px(4.));
    cx.simulate_mouse_move(over, None, Default::default());
    draw(cx);
    assert_eq!(
        editor.read_with(cx, |e, _| e.table_hover.clone()),
        vec![
            (table, crate::TableLine::Column(1)),
            (table, crate::TableLine::Row(1))
        ]
    );
    let grip = editor.read_with(cx, |e, _| {
        e.table_grips_at(over)
            .into_iter()
            .find(|(_, l, _)| *l == crate::TableLine::Column(1))
            .unwrap()
            .2
    });
    cx.simulate_mouse_move(grip.center(), None, Default::default());
    cx.simulate_click(grip.center(), Default::default());
    draw(cx);
    editor.read_with(cx, |e, _| {
        assert!(e.table_menu_open());
        assert!(e.model.whole_columns_selected());
        assert_eq!(e.table_menu_align(), Some(crate::ColumnAlign::None));
    });
    // Alignment from the menu keeps it open and shows the new value.
    editor.update(cx, |e, cx| {
        e.table_menu_action(
            crate::TableEdit::SetColumnAlign(crate::ColumnAlign::Right),
            cx,
        )
    });
    draw(cx);
    assert_eq!(
        source(&editor, cx),
        "intro\n\n| a | b |\n| --- | ---: |\n| 1 | 2 |\n\nafter"
    );
    assert_eq!(
        editor.read_with(cx, |e, _| e.table_menu_align()),
        Some(crate::ColumnAlign::Right)
    );
    // Insert column left: one step, the menu closes.
    editor.update(cx, |e, cx| {
        e.table_menu_action(crate::TableEdit::AddColumnLeft, cx)
    });
    draw(cx);
    assert!(!editor.read_with(cx, |e, _| e.table_menu_open()));
    assert_eq!(
        source(&editor, cx),
        "intro\n\n| a |  | b |\n| --- | --- | ---: |\n| 1 |  | 2 |\n\nafter"
    );
    keys(cx, "M-z");
    assert_eq!(
        source(&editor, cx),
        "intro\n\n| a | b |\n| --- | ---: |\n| 1 | 2 |\n\nafter"
    );
    // Row menu on the header: Delete row is disabled.
    editor.update(cx, |e, cx| {
        e.open_table_menu_for(table, crate::TableLine::Row(0), cx)
    });
    draw(cx);
    editor.update(cx, |e, cx| {
        e.table_menu_action(crate::TableEdit::RemoveRow, cx)
    });
    draw(cx);
    assert!(editor.read_with(cx, |e, _| e.table_menu_open()));
    assert!(source(&editor, cx).contains("| a | b |"));
    // Escape closes it.
    keys(cx, "escape");
    assert!(!editor.read_with(cx, |e, _| e.table_menu_open()));
    // Body row menu: Delete row works.
    editor.update(cx, |e, cx| {
        e.open_table_menu_for(table, crate::TableLine::Row(1), cx)
    });
    editor.update(cx, |e, cx| {
        e.table_menu_action(crate::TableEdit::RemoveRow, cx)
    });
    draw(cx);
    assert_eq!(
        source(&editor, cx),
        "intro\n\n| a | b |\n| --- | ---: |\n\nafter"
    );
}

// ---- D20 QA: aligned cells and grip geometry ---------------------------------

const ALIGNED: &str = "| Left | Centre | Right | None |\n| :--- | :---: | ---: | --- |\n| a | centred | 42 | plain |\n| a longer left cell whose text should wrap onto a second line in the column | x | 1234567 | y |";

/// Leaf `ix`: its text bounds, unshifted text width, and caret x at 0 / end.
fn cell_carets(
    editor: &Entity<BlockEditorState>,
    cx: &VisualTestContext,
    ix: usize,
) -> (gpui::Bounds<Pixels>, Pixels, Pixels) {
    editor.read_with(cx, |e, _| {
        let f = e.frame.borrow();
        let leaf = &f.leaves[ix];
        (
            leaf.bounds(),
            leaf.caret_point(0).x,
            leaf.caret_point(leaf.info.len).x,
        )
    })
}

#[gpui::test]
fn d20_caret_x_follows_cell_alignment(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, ALIGNED);
    // Row 1: a (Left), "centred" (Centre), 42 (Right), plain (None).
    let (b, x0, x1) = cell_carets(&editor, cx, 4);
    assert_eq!(x0, b.left(), "left");
    let (b, x0, x1c) = cell_carets(&editor, cx, 5);
    let w = x1c - x0;
    assert!(
        (x0 - (b.left() + (b.size.width - w) / 2.)).abs() < px(0.6),
        "centre"
    );
    let (b, x0, x1r) = cell_carets(&editor, cx, 6);
    assert!(
        (x1r - b.right()).abs() < px(0.6),
        "right end at the right edge"
    );
    assert!(x0 > b.left(), "right start shifted");
    let (b, x0n, _) = cell_carets(&editor, cx, 7);
    assert_eq!(x0n, b.left(), "none");
    let _ = x1;
}

#[gpui::test]
fn d20_clicks_in_aligned_cells_land_where_the_text_is(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, ALIGNED);
    // Click just right of the "42" text: caret after "42" in that cell.
    let (b, _, end) = cell_carets(&editor, cx, 6);
    let y = b.center().y;
    cx.simulate_click(gpui::point(end - px(1.), y), Modifiers::none());
    draw(cx);
    let id42 = editor.read_with(cx, |e, _| e.frame.borrow().leaves[6].info.block);
    assert_eq!(
        editor.read_with(cx, |e, _| e.model().caret()),
        Some(BlockPosition::new(id42, 2))
    );
    // Click in the empty space left of "42" (the cell's slack and padding):
    // still that cell, at its start.
    let cells = editor.read_with(cx, |e, _| e.frame.borrow().cell_boxes.get(&id42).copied());
    let cell = cells.unwrap();
    cx.simulate_click(gpui::point(cell.left() + px(3.), y), Modifiers::none());
    draw(cx);
    assert_eq!(
        editor.read_with(cx, |e, _| e.model().caret()),
        Some(BlockPosition::new(id42, 0))
    );
    // The centred cell: a click on its first glyph's left half is offset 0.
    let (b5, x0, _) = cell_carets(&editor, cx, 5);
    cx.simulate_click(gpui::point(x0 + px(1.), b5.center().y), Modifiers::none());
    draw(cx);
    let idc = editor.read_with(cx, |e, _| e.frame.borrow().leaves[5].info.block);
    assert_eq!(
        editor.read_with(cx, |e, _| e.model().caret()),
        Some(BlockPosition::new(idc, 0))
    );
}

/// Every probe point inside the table: the hovered column / row (grips)
/// match the cell a click there would hit, and grips sit centred above the
/// column / beside the row.
fn assert_grips_match_cells(editor: &Entity<BlockEditorState>, cx: &VisualTestContext, what: &str) {
    editor.read_with(cx, |e, _| {
        let f = e.frame.borrow();
        assert!(!f.grids.is_empty(), "{what}: a table grid");
        let g = f.grids[0].clone();
        // Columns and rows tile the table.
        for w in g.cols.windows(2) {
            assert!(
                (w[0].1 - w[1].0).abs() < px(1.5),
                "{what}: columns touch {:?}",
                g.cols
            );
        }
        for w in g.rows.windows(2) {
            assert!(
                (w[0].1 - w[1].0).abs() < px(1.5),
                "{what}: rows touch {:?}",
                g.rows
            );
        }
        let grid = crate::table::grid(&e.model.doc, g.table);
        drop(f);
        for (r, (t, bt)) in g.rows.iter().enumerate() {
            for (c, (l, rt)) in g.cols.iter().enumerate() {
                // In a table scrolled sideways, only what shows of each column.
                let (l, rt) = (&(*l).max(g.bounds.left()), &(*rt).min(g.bounds.right()));
                if rt <= l {
                    continue;
                }
                for fx in [0.1f32, 0.5, 0.9] {
                    let at = gpui::point(*l + (*rt - *l) * fx, (*t + *bt) / 2.);
                    let grips = e.table_grips_at(at);
                    assert_eq!(grips.len(), 2, "{what}");
                    assert_eq!(grips[0].1, crate::TableLine::Column(c), "{what} at {at:?}");
                    assert_eq!(grips[1].1, crate::TableLine::Row(r), "{what} at {at:?}");
                    let mid = (*l + *rt) / 2.;
                    assert!(
                        (grips[0].2.center().x - mid).abs() < px(1.),
                        "{what}: column grip centred"
                    );
                    assert!(
                        grips[0].2.bottom() <= g.bounds.top(),
                        "{what}: column grip above"
                    );
                    assert!(
                        grips[1].2.right() <= g.bounds.left(),
                        "{what}: row grip left"
                    );
                    let hit = e.frame.borrow().hit_test(at).unwrap();
                    assert_eq!(hit.block, grid[r][c], "{what}: hit test at {at:?}");
                }
            }
        }
    });
}

#[gpui::test]
fn d20_grips_and_hits_match_cells_for_aligned_uneven_wrapped_tables(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, ALIGNED);
    assert_grips_match_cells(&editor, cx, "aligned + wrapped");
    let (editor, cx) = open(
        cx,
        "| k | value |\n| --- | ---: |\n| one | 1 |\n| two | 22 |",
    );
    assert_grips_match_cells(&editor, cx, "left + right, uneven");
    let (editor, cx) = open(
        cx,
        "| a | b | c |\n| :---: | :---: | :---: |\n| 1 | 22 | 333 |",
    );
    assert_grips_match_cells(&editor, cx, "all centred");
    // After inserting and deleting columns the grid follows.
    caret_at(&editor, cx, 3, 0);
    keys(cx, "M-alt-right");
    assert_grips_match_cells(&editor, cx, "column inserted");
    keys(cx, "M-alt-left");
    assert_grips_match_cells(&editor, cx, "two inserted");
    let table = editor.read_with(cx, |e, _| e.frame.borrow().grids[0].table);
    editor.update(cx, |e, _| {
        e.model
            .select_table_line(table, crate::TableLine::Column(0))
            .unwrap();
    });
    keys(cx, "M-alt-backspace");
    assert_grips_match_cells(&editor, cx, "column deleted");
}

struct Resizable(Entity<BlockEditorState>, gpui::ScrollHandle, f32);

impl Render for Resizable {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("scroller")
            .w(px(self.2))
            .h(px(200.))
            .overflow_y_scroll()
            .track_scroll(&self.1)
            .child(BlockEditor::new(&self.0))
    }
}

#[gpui::test]
fn d20_grips_follow_resize_and_scroll(cx: &mut TestAppContext) {
    cx.update(crate::init_for_tests);
    let source = format!(
        "{}\n\n{ALIGNED}\n\n{}",
        "para\n\n".repeat(12),
        "tail\n\n".repeat(12)
    );
    let scroll = gpui::ScrollHandle::new();
    let s2 = scroll.clone();
    let (root, cx) = cx.add_window_view(move |window, cx| {
        let editor = cx.new(|cx| BlockEditorState::new(window, cx).with_source(&source));
        Resizable(editor, s2, 700.)
    });
    let editor = root.read_with(cx, |r, _| r.0.clone());
    draw(cx);
    // Scroll the table into view, then check.
    scroll.set_offset(gpui::point(px(0.), px(-300.)));
    draw(cx);
    draw(cx);
    assert_grips_match_cells(&editor, cx, "scrolled");
    let top_before = editor.read_with(cx, |e, _| e.frame.borrow().grids[0].bounds.top());
    scroll.set_offset(gpui::point(px(0.), px(-340.)));
    draw(cx);
    draw(cx);
    let top_after = editor.read_with(cx, |e, _| e.frame.borrow().grids[0].bounds.top());
    assert!(
        (top_before - top_after - px(40.)).abs() < px(1.),
        "{top_before:?} {top_after:?}"
    );
    assert_grips_match_cells(&editor, cx, "scrolled further");
    root.update(cx, |r, cx| {
        r.2 = 420.;
        cx.notify();
    });
    draw(cx);
    draw(cx);
    assert_grips_match_cells(&editor, cx, "narrower window");
}

/// The first table's sideways scroll handle, from the last frame.
fn table_scroll(editor: &Entity<BlockEditorState>, cx: &VisualTestContext) -> gpui::ScrollHandle {
    editor.read_with(cx, |e, _| {
        let table = e.frame.borrow().grids[0].table;
        e.table_scrolls.borrow()[&table.as_u64()].clone()
    })
}

#[gpui::test]
fn table_columns_share_the_text_column_by_their_text(cx: &mut TestAppContext) {
    let (editor, cx) = open(
        cx,
        "| Name | Description | Qty |\n| --- | --- | --- |\n\
         | a | a long description that would wrap into a tall stack of lines if squeezed | 1 |\n\
         | b | short | 22 |",
    );
    let (g, content) = editor.read_with(cx, |e, _| {
        let f = e.frame.borrow();
        (f.grids[0].clone(), f.content.unwrap())
    });
    let width = |c: usize| g.cols[c].1 - g.cols[c].0;
    // The table fills the text column.
    assert!(
        (g.bounds.left() - content.left()).abs() < px(1.)
            && (g.bounds.right() - content.right()).abs() < px(1.),
        "{:?} in {content:?}",
        g.bounds
    );
    // The long column takes the room the short ones don't need; those two are alike.
    assert!(
        width(1) > width(0) * 2. && width(1) > width(2) * 2.,
        "{:?}",
        g.cols
    );
    assert!((width(0) - width(2)).abs() < px(1.), "{:?}", g.cols);
    // None is narrower than the minimum.
    let min = editor.read_with(cx, |e, _| {
        e.frame.borrow().rem_size * crate::draw::TABLE_COLUMN_MIN_REMS
    });
    assert!(width(0) >= min - px(1.), "{:?} {min:?}", g.cols);
    // It fits, so it doesn't scroll, even when asked to.
    let scroll = table_scroll(&editor, cx);
    assert_eq!(scroll.max_offset().x, px(0.));
    let cell = editor.read_with(cx, |e, _| e.frame.borrow().leaves[4].bounds());
    cx.simulate_event(gpui::ScrollEvent {
        position: cell.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(-80.), px(0.))),
        ..Default::default()
    });
    draw(cx);
    assert_eq!(scroll.offset().x, px(0.));
    let after = editor.read_with(cx, |e, _| e.frame.borrow().leaves[4].bounds());
    assert_eq!(after, cell);
}

#[gpui::test]
fn a_table_wider_than_the_page_scrolls_and_clicks_land_in_the_cell_shown(cx: &mut TestAppContext) {
    // Eight columns at their minimum are wider than the 600 px page.
    let (editor, cx) = open(
        cx,
        "| a | b | c | d | e | f | g | h |\n| --- | --- | --- | --- | --- | --- | --- | --- |\n\
         | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 |",
    );
    let scroll = table_scroll(&editor, cx);
    assert!(
        scroll.max_offset().x > px(100.),
        "{:?}",
        scroll.max_offset()
    );
    let (g, content) = editor.read_with(cx, |e, _| {
        let f = e.frame.borrow();
        (f.grids[0].clone(), f.content.unwrap())
    });
    // It shows in the text column, and is laid out past it.
    assert!(g.bounds.right() <= content.right() + px(1.), "{g:?}");
    assert!(g.cols[7].1 > content.right(), "{g:?}");
    assert_grips_match_cells(&editor, cx, "wider than the page");
    // Cell "8" (leaf 15) is out of view: no click finds it, the caret there wouldn't show.
    let hidden = editor.read_with(cx, |e, _| {
        let f = e.frame.borrow();
        let leaf = &f.leaves[15];
        (leaf.bounds(), leaf.caret_shows(0))
    });
    assert!(
        hidden.0.left() > g.bounds.right() && !hidden.1,
        "{hidden:?}"
    );

    // A sideways swipe over the table scrolls it; a wheel turned down doesn't.
    let over = g.bounds.center();
    cx.simulate_event(gpui::ScrollEvent {
        position: over,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-40.))),
        ..Default::default()
    });
    draw(cx);
    assert_eq!(scroll.offset().x, px(0.));
    cx.simulate_event(gpui::ScrollEvent {
        position: over,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(-10000.), px(0.))),
        ..Default::default()
    });
    draw(cx);
    draw(cx);
    assert_eq!(scroll.offset().x, -scroll.max_offset().x);
    assert_grips_match_cells(&editor, cx, "scrolled to its end");

    // Cell "8" shows now: clicking it puts the caret in it.
    let id8 = editor.read_with(cx, |e, _| e.frame.borrow().leaves[15].info.block);
    let (b8, shows) = editor.read_with(cx, |e, _| {
        let f = e.frame.borrow();
        (f.leaves[15].bounds(), f.leaves[15].caret_shows(1))
    });
    assert!(shows && b8.right() <= content.right(), "{b8:?}");
    let at = gpui::point(b8.right() - px(1.), b8.center().y);
    cx.simulate_click(at, Modifiers::none());
    draw(cx);
    assert_eq!(
        editor.read_with(cx, |e, _| e.model().caret()),
        Some(BlockPosition::new(id8, 1))
    );
    // Its column's grip is over it, inside the table.
    let grips = editor.read_with(cx, |e, _| e.table_grips_at(at));
    assert_eq!(grips[0].1, crate::TableLine::Column(7));
    assert!(grips[0].2.right() <= g.bounds.right(), "{grips:?}");
    // Cell "a" is scrolled away now; the row grip and the corner handle stay at the left of
    // what shows.
    let g = editor.read_with(cx, |e, _| e.frame.borrow().grids[0].clone());
    assert!(g.cols[0].1 < g.bounds.left(), "{g:?}");
    assert!(grips[1].2.right() <= g.bounds.left() && grips[1].2.left() > content.left() - px(20.));
    // A click at the table's left edge lands in what shows there, not in the hidden "1".
    let row1 = g.rows[1];
    cx.simulate_click(
        gpui::point(g.bounds.left() + px(2.), (row1.0 + row1.1) / 2.),
        Modifiers::none(),
    );
    draw(cx);
    let caret = editor.read_with(cx, |e, _| e.model().caret()).unwrap();
    let ix = editor.read_with(cx, |e, _| e.frame.borrow().index[&caret.block]);
    assert!(ix > 8 && ix < 15, "a cell of row 1 that shows, not {ix}");

    // The caret moved by the keyboard into a cell out of view scrolls the table to it.
    for _ in 8..ix {
        keys(cx, "shift-tab");
    }
    draw(cx);
    let one = editor.read_with(cx, |e, _| e.frame.borrow().leaves[8].info.block);
    let caret = editor.read_with(cx, |e, _| e.model().caret()).unwrap();
    assert_eq!(caret.block, one);
    assert_eq!(scroll.offset().x, px(0.));
    let shows = editor.read_with(cx, |e, _| e.frame.borrow().leaves[8].caret_shows(0));
    assert!(shows);
}

#[gpui::test]
fn d20_grab_cursor_over_a_grip(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, ALIGNED);
    let over = editor.read_with(cx, |e, _| {
        let g = e.frame.borrow().grids[0].clone();
        gpui::point(
            (g.cols[2].0 + g.cols[2].1) / 2.,
            (g.rows[1].0 + g.rows[1].1) / 2.,
        )
    });
    cx.simulate_mouse_move(over, None, Modifiers::none());
    draw(cx);
    assert!(!editor.read_with(cx, |e, _| e.grip_hover));
    let grip = editor.read_with(cx, |e, _| e.table_grips_at(over)[0].2);
    cx.simulate_mouse_move(grip.center(), None, Modifiers::none());
    draw(cx);
    assert!(editor.read_with(cx, |e, _| e.grip_hover));
}

// ---- D21: platform text-editing shortcuts ---------------------------------

const WD: &str = if cfg!(target_os = "macos") {
    "alt"
} else {
    "ctrl"
};

fn act(cx: &mut VisualTestContext, action: impl gpui::Action) {
    cx.update(|window, cx| window.dispatch_action(Box::new(action), cx));
    draw(cx);
}

fn caret_pos(editor: &Entity<BlockEditorState>, cx: &VisualTestContext) -> (usize, usize) {
    editor.read_with(cx, |e, _| {
        let c = e.model().caret().unwrap();
        let ix = e
            .model()
            .document()
            .leaves()
            .position(|l| l.id() == c.block)
            .unwrap();
        (ix, c.offset)
    })
}

#[gpui::test]
fn word_delete_in_a_paragraph_coalesces_and_undoes(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "hello brave world");
    caret_at(&editor, cx, 0, 11);
    keys(cx, &format!("{WD}-backspace"));
    assert_eq!(source(&editor, cx), "hello  world");
    caret_at(&editor, cx, 0, 6);
    // The caret move breaks coalescing: a separate undo step.
    keys(cx, &format!("{WD}-delete"));
    assert_eq!(source(&editor, cx), "hello ");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "hello  world");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "hello brave world");
}

#[gpui::test]
fn consecutive_word_deletes_are_one_undo_step(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "one two three four");
    caret_at(&editor, cx, 0, 13);
    keys(cx, &format!("{WD}-backspace {WD}-backspace"));
    assert_eq!(source(&editor, cx), "one  four");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "one two three four");
}

#[gpui::test]
fn line_deletes_are_their_own_undo_step(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "alpha beta gamma");
    caret_at(&editor, cx, 0, 10);
    act(cx, crate::state::DeleteToLineStart);
    assert_eq!(source(&editor, cx), " gamma");
    act(cx, crate::state::DeleteToLineEnd);
    assert_eq!(source(&editor, cx), "");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), " gamma");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "alpha beta gamma");
}

#[gpui::test]
fn a_selection_is_all_any_delete_shortcut_removes(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "hello world");
    for run in 0..4 {
        editor.update(cx, |e, cx| {
            let id = e.model().document().leaves().next().unwrap().id();
            e.set_selection(
                BlockSelection::Text {
                    anchor: BlockPosition::new(id, 2),
                    head: BlockPosition::new(id, 4),
                },
                cx,
            )
            .unwrap();
        });
        match run {
            0 => keys(cx, &format!("{WD}-backspace")),
            1 => keys(cx, &format!("{WD}-delete")),
            2 => act(cx, crate::state::DeleteToLineStart),
            _ => act(cx, crate::state::DeleteToLineEnd),
        }
        assert_eq!(source(&editor, cx), "heo world");
        keys(cx, "M-z");
        assert_eq!(source(&editor, cx), "hello world");
    }
}

/// At a block's start, word and line deletes are a plain Backspace (join,
/// lift, heading to paragraph), and Delete-forward at the end a plain Delete.
#[gpui::test]
fn at_block_edges_the_shortcuts_are_plain_backspace_and_delete(cx: &mut TestAppContext) {
    let cases: [(&str, usize, usize, bool); 6] = [
        ("one\n\ntwo", 1, 0, false),
        ("# Title", 0, 0, false),
        ("intro\n\n## Title", 1, 0, false),
        ("- a\n- b", 1, 0, false),
        ("> quoted\n\nafter", 0, 0, false),
        ("one\n\ntwo", 0, 3, true),
    ];
    for (src, leaf, off, forward) in cases {
        let plain = {
            let (editor, cx) = open(cx, src);
            caret_at(&editor, cx, leaf, off);
            keys(cx, if forward { "delete" } else { "backspace" });
            source(&editor, cx)
        };
        assert_ne!(plain, src);
        for run in 0..2 {
            let (editor, cx) = open(cx, src);
            caret_at(&editor, cx, leaf, off);
            match (run, forward) {
                (0, false) => keys(cx, &format!("{WD}-backspace")),
                (0, true) => keys(cx, &format!("{WD}-delete")),
                (_, false) => act(cx, crate::state::DeleteToLineStart),
                (_, true) => act(cx, crate::state::DeleteToLineEnd),
            }
            assert_eq!(source(&editor, cx), plain, "{src:?} run {run}");
        }
    }
}

#[gpui::test]
fn word_and_line_deletes_inside_headings_lists_and_quotes(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "# Hello world");
    caret_at(&editor, cx, 0, 6);
    act(cx, crate::state::DeleteToLineStart);
    assert_eq!(source(&editor, cx), "# world");

    let (editor, cx) = open(cx, "- one two three\n- next");
    caret_at(&editor, cx, 0, 7);
    keys(cx, &format!("{WD}-backspace"));
    assert_eq!(source(&editor, cx), "- one  three\n- next");
    act(cx, crate::state::DeleteToLineEnd);
    assert_eq!(source(&editor, cx), "- one \n- next");

    let (editor, cx) = open(cx, "> one two\n\nafter");
    caret_at(&editor, cx, 0, 4);
    act(cx, crate::state::DeleteToLineStart);
    assert_eq!(source(&editor, cx), "> two\n\nafter");
    keys(cx, &format!("{WD}-delete"));
    assert_eq!(caret_pos(&editor, cx), (0, 0));
}

#[gpui::test]
fn code_block_lines_are_newline_lines(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "```\nab cd\nef gh\n```");
    caret_at(&editor, cx, 0, 11);
    act(cx, crate::state::DeleteToLineStart);
    assert_eq!(source(&editor, cx), "```\nab cd\n\n```");
    // At a code line's start: a plain Backspace (removes the newline).
    act(cx, crate::state::DeleteToLineStart);
    assert_eq!(source(&editor, cx), "```\nab cd\n```");
    caret_at(&editor, cx, 0, 2);
    act(cx, crate::state::DeleteToLineEnd);
    assert_eq!(source(&editor, cx), "```\nab\n```");

    let (editor, cx) = open(cx, "```\nab cd\nef gh\n```");
    caret_at(&editor, cx, 0, 2);
    act(cx, crate::state::DeleteToLineEnd);
    assert_eq!(source(&editor, cx), "```\nab\nef gh\n```");
    caret_at(&editor, cx, 0, 2);
    keys(cx, &format!("{WD}-backspace"));
    assert_eq!(source(&editor, cx), "```\n\nef gh\n```");
}

#[gpui::test]
fn table_cell_deletes_stay_in_the_cell(cx: &mut TestAppContext) {
    let src = "| ab cd | x |\n| --- | --- |\n| y | z |";
    let (editor, cx) = open(cx, src);
    caret_at(&editor, cx, 0, 5);
    keys(cx, &format!("{WD}-backspace"));
    assert_eq!(source(&editor, cx), "| ab | x |\n| --- | --- |\n| y | z |");
    keys(cx, &format!("{WD}-backspace"));
    assert_eq!(source(&editor, cx), "|  | x |\n| --- | --- |\n| y | z |");
    let emptied = source(&editor, cx);
    // At the cell's edges: nothing, never a join.
    keys(cx, &format!("{WD}-backspace {WD}-delete"));
    act(cx, crate::state::DeleteToLineStart);
    act(cx, crate::state::DeleteToLineEnd);
    assert_eq!(source(&editor, cx), emptied);
    assert_eq!(caret_pos(&editor, cx), (0, 0));

    let (editor, cx) = open(cx, src);
    for (leaf, off) in [(1, 0), (1, 1), (0, 5), (2, 0)] {
        caret_at(&editor, cx, leaf, off);
        if off == 0 {
            keys(cx, &format!("{WD}-backspace"));
            act(cx, crate::state::DeleteToLineStart);
        } else {
            keys(cx, &format!("{WD}-delete"));
            act(cx, crate::state::DeleteToLineEnd);
        }
        assert_eq!(source(&editor, cx), src, "cell {leaf} at {off}");
    }
    // Inside a cell, line deletes take the cell's text on that side.
    caret_at(&editor, cx, 0, 2);
    act(cx, crate::state::DeleteToLineEnd);
    assert_eq!(source(&editor, cx), "| ab | x |\n| --- | --- |\n| y | z |");
}

#[gpui::test]
fn word_deletes_stop_at_atoms_and_ignore_marks(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "a b![pic](x.png)cd ef");
    // Text: "a b" U+FFFC "cd ef"; caret after "cd".
    caret_at(&editor, cx, 0, 8);
    keys(cx, &format!("{WD}-backspace"));
    assert_eq!(source(&editor, cx), "a b![pic](x.png) ef");
    keys(cx, &format!("{WD}-backspace"));
    assert_eq!(source(&editor, cx), "a b ef");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "a b![pic](x.png)cd ef");
    caret_at(&editor, cx, 0, 2);
    keys(cx, &format!("{WD}-delete"));
    assert_eq!(source(&editor, cx), "a ![pic](x.png)cd ef");
    keys(cx, &format!("{WD}-delete"));
    assert_eq!(source(&editor, cx), "a cd ef");

    // A word split across marks goes as one word; the marks of what stays
    // are kept.
    let (editor, cx) = open(cx, "x ab**cd** **ef**");
    caret_at(&editor, cx, 0, 6);
    keys(cx, &format!("{WD}-backspace"));
    assert_eq!(source(&editor, cx), "x  **ef**");
}

#[gpui::test]
fn line_deletes_follow_the_visual_line(cx: &mut TestAppContext) {
    let long = "word ".repeat(60);
    let long = long.trim_end();
    let (editor, cx) = open(cx, long);
    caret_at(&editor, cx, 0, 0);
    keys(cx, "end");
    let (_, first_end) = caret_pos(&editor, cx);
    assert!(first_end > 0 && first_end < long.len());
    let at = first_end + 12;
    caret_at(&editor, cx, 0, at);
    act(cx, crate::state::DeleteToLineStart);
    let after = source(&editor, cx);
    let removed = long.len() - after.len();
    assert!(removed > 0 && removed <= 13, "removed {removed}");
    assert!(after.starts_with(&long[..first_end]));
    assert_eq!(&after[at - removed..], &long[at..]);

    let (editor, cx) = open(cx, long);
    caret_at(&editor, cx, 0, 3);
    act(cx, crate::state::DeleteToLineEnd);
    let after = source(&editor, cx);
    assert!(after.starts_with("wor"));
    assert!(
        after.len() > long.len() / 2,
        "only the first visual line goes"
    );
}

#[gpui::test]
fn paragraph_motion_goes_to_block_edges(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "ab\n\ncd");
    caret_at(&editor, cx, 0, 1);
    act(cx, crate::state::MoveParagraphEnd);
    assert_eq!(caret_pos(&editor, cx), (0, 2));
    act(cx, crate::state::MoveParagraphEnd);
    assert_eq!(caret_pos(&editor, cx), (1, 2));
    act(cx, crate::state::MoveParagraphStart);
    assert_eq!(caret_pos(&editor, cx), (1, 0));
    act(cx, crate::state::MoveParagraphStart);
    assert_eq!(caret_pos(&editor, cx), (0, 0));
    act(cx, crate::state::SelectParagraphEnd);
    editor.read_with(cx, |e, _| match e.selection() {
        BlockSelection::Text { anchor, head } => {
            assert_eq!((anchor.offset, head.offset), (0, 2));
        }
        other => panic!("{other:?}"),
    });
}

#[gpui::test]
fn existing_home_end_bindings_cover_line_motion(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "one two");
    caret_at(&editor, cx, 0, 3);
    keys(cx, "shift-end");
    editor.read_with(cx, |e, _| match e.selection() {
        BlockSelection::Text { anchor, head } => {
            assert_eq!((anchor.offset, head.offset), (3, 7));
        }
        other => panic!("{other:?}"),
    });
    keys(cx, "home");
    assert_eq!(caret_pos(&editor, cx), (0, 0));
}

/// D21 review: word deletes coalesce with each other, never with plain
/// Backspace / Delete.
#[gpui::test]
fn word_deletes_do_not_coalesce_with_plain_deletes(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "one two three four");
    caret_at(&editor, cx, 0, 18);
    keys(
        cx,
        &format!("backspace {WD}-backspace {WD}-backspace backspace"),
    );
    assert_eq!(source(&editor, cx), "one two");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "one two ");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "one two three fou");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "one two three four");

    let (editor, cx) = open(cx, "one two three");
    caret_at(&editor, cx, 0, 0);
    keys(cx, &format!("delete {WD}-delete"));
    assert_eq!(source(&editor, cx), " two three");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), "ne two three");
}

#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn ctrl_up_and_down_move_by_paragraph(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "ab\n\ncd");
    caret_at(&editor, cx, 0, 1);
    keys(cx, "ctrl-down ctrl-down");
    assert_eq!(caret_pos(&editor, cx), (1, 2));
    keys(cx, "ctrl-up");
    assert_eq!(caret_pos(&editor, cx), (1, 0));
    keys(cx, "ctrl-shift-up");
    assert_eq!(caret_pos(&editor, cx), (0, 0));
    editor.read_with(cx, |e, _| match e.selection() {
        BlockSelection::Text { anchor, head } => assert_ne!(anchor, head),
        other => panic!("{other:?}"),
    });
}

// ---- D22: drag to reorder --------------------------------------------------

fn top_bounds(
    editor: &Entity<BlockEditorState>,
    cx: &VisualTestContext,
) -> Vec<gpui::Bounds<Pixels>> {
    editor.read_with(cx, |e, _| {
        e.top_level_bounds()
            .into_iter()
            .map(|(_, _, b)| b)
            .collect()
    })
}

/// D22 after review: only tables and code blocks have drag handles; their
/// edge shows the open hand, a drag shows the drop line, a drop is one undo
/// step.
#[gpui::test]
fn dragging_a_code_block_by_its_handle_opens_a_gap_and_drops_there(cx: &mut TestAppContext) {
    let src = "first\n\n## second\n\n```\ncode\n```\n\nfourth";
    let (editor, cx) = open(cx, src);
    let b = top_bounds(&editor, cx);
    assert_eq!(b.len(), 4);
    let start = gpui::point(b[2].left() - px(4.), b[2].center().y);
    cx.simulate_mouse_move(start, None, Modifiers::none());
    draw(cx);
    assert!(
        editor.read_with(cx, |e, _| e.grip_hover),
        "open hand on the handle"
    );
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    let over = gpui::point(start.x, b[0].center().y + px(2.));
    cx.simulate_mouse_move(over, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    // The blocks around the gap make room for it; nothing else marks it.
    let drop = editor.read_with(cx, |e, _| {
        e.block_drag.filter(|d| d.active).and_then(|d| d.drop)
    });
    assert_eq!(drop, Some(1));
    cx.simulate_mouse_up(over, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert_eq!(
        source(&editor, cx),
        "first\n\n```\ncode\n```\n\n## second\n\nfourth"
    );
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), src);
}

#[gpui::test]
fn text_blocks_have_no_drag_handle(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "first\n\n- item\n\n> quote\n\n# head");
    for b in top_bounds(&editor, cx) {
        let at = gpui::point(b.left() - px(4.), b.center().y);
        assert!(editor.read_with(cx, |e, _| e.drag_handle_at(at).is_none()));
        let inside = gpui::point(b.left() + px(2.), b.center().y);
        cx.simulate_mouse_down(inside, MouseButton::Left, Modifiers::none());
        let far = gpui::point(inside.x, inside.y + px(60.));
        cx.simulate_mouse_move(far, Some(MouseButton::Left), Modifiers::none());
        cx.simulate_mouse_up(far, MouseButton::Left, Modifiers::none());
        draw(cx);
        assert!(editor.read_with(cx, |e, _| e.block_drag.is_none() && !e.grip_hover));
        assert_eq!(source(&editor, cx), "first\n\n- item\n\n> quote\n\n# head");
    }
}

#[gpui::test]
fn dragging_a_table_by_its_handle_moves_it_whole(cx: &mut TestAppContext) {
    let src = "a\n\n| x | y |\n| --- | --- |\n| 1 | 2 |\n\nb";
    let (editor, cx) = open(cx, src);
    let b = top_bounds(&editor, cx);
    assert_eq!(b.len(), 3);
    let start = table_handle_point(&editor, cx);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    let over = gpui::point(start.x, b[0].top() + px(1.));
    cx.simulate_mouse_move(over, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(over, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert_eq!(
        source(&editor, cx),
        "| x | y |\n| --- | --- |\n| 1 | 2 |\n\na\n\nb"
    );
}

/// The part of the first table's corner handle inside the editor (the test
/// root has no padding, so the outer half is off-window).
fn table_handle_point(
    editor: &Entity<BlockEditorState>,
    cx: &mut VisualTestContext,
) -> gpui::Point<Pixels> {
    editor.read_with(cx, |e, _| {
        let (_, h) = e.table_handles()[0];
        gpui::point(h.right() - px(2.), h.bottom() - px(2.))
    })
}

/// The whole-table handle is a square at the frame's outer top-left corner,
/// clear of the row and column grips; the table's left edge (where the row
/// grips are) no longer node-selects the table.
#[gpui::test]
fn table_corner_handle_is_separate_from_row_and_column_grips(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "a\n\n| x | y |\n| --- | --- |\n| 1 | 2 |\n\nb");
    let (table, handle, grid) = editor.read_with(cx, |e, _| {
        let (table, handle) = e.table_handles()[0];
        (table, handle, e.frame.borrow().grids[0].bounds)
    });
    assert_eq!(handle.size.width, handle.size.height, "square");
    assert!(
        handle.left() < grid.left() && handle.top() < grid.top(),
        "outside, top-left"
    );
    // No grip of any row or column overlaps it, wherever the pointer is.
    for at in [handle.center(), grid.origin, grid.center()] {
        for (_, _, grip) in editor.read_with(cx, |e, _| e.table_grips_at(at)) {
            assert!(!grip.intersects(&handle), "{grip:?} vs {handle:?}");
        }
    }
    let row_grip_spot = gpui::point(grid.left() + px(2.), grid.center().y);
    assert!(editor.read_with(cx, |e, _| e.block_handle_at(row_grip_spot).is_none()));
    let on_handle = table_handle_point(&editor, cx);
    assert_eq!(
        editor.read_with(cx, |e, _| e.drag_handle_at(on_handle)),
        Some(table)
    );
}

/// Richard (8 Nov 2026): type the closing delimiter first, move back, type
/// the opening one. Word and phrase, every mark, Unicode, and undo.
#[gpui::test]
fn inline_mark_rules_fire_closing_first(cx: &mut TestAppContext) {
    for (typed, back, delim, expected, plain) in [
        ("a word`", 5, "`", "a `word`", "a word"),
        ("a two words`", 10, "`", "a `two words`", "a two words"),
        ("a café ünï*", 9, "*", "a *café ünï*", "a café ünï"),
        ("a bold**", 6, "**", "a **bold**", "a bold"),
        ("a gone~~", 6, "~~", "a ~~gone~~", "a gone"),
    ] {
        let (editor, cx) = open(cx, "");
        type_chars(cx, typed);
        assert_eq!(leaf_text(&editor, cx, 0), typed, "no early rule: {typed}");
        keys(cx, &vec!["left"; back].join(" "));
        type_chars(cx, delim);
        assert_eq!(source(&editor, cx), expected, "{typed}");
        assert_eq!(leaf_text(&editor, cx, 0), plain, "delimiters dropped");
        // The caret stays in front of the span; typing there is unmarked.
        type_text(cx, "z");
        assert_eq!(
            source(&editor, cx),
            format!("a z{}", &expected[2..]),
            "{typed}"
        );
        keys(cx, "M-z");
        assert_eq!(source(&editor, cx), expected);
        keys(cx, "M-z");
        let restored = format!("a {delim}{}", &typed[2..]);
        assert_eq!(
            leaf_text(&editor, cx, 0),
            restored,
            "undo restores the delimiters"
        );
        keys(cx, "M-shift-z");
        assert_eq!(source(&editor, cx), expected, "redo");
    }
}

/// Closing-first stays literal where it should: inside words, escaped,
/// unmatched, space-padded, in code, and half of a `**` run.
#[gpui::test]
fn closing_first_rules_leave_literal_punctuation(cx: &mut TestAppContext) {
    for (src, offset, typed, want) in [
        ("ab*", 1, "*", "a*b*"),       // opening inside a word
        ("a b*c", 2, "*", "a *b*c"),   // closing inside a word
        ("a \\b*", 3, "*", "a \\*b*"), // escaped opening (typed after `\`)
        ("a b", 2, "*", "a *b"),       // nothing to close
        ("a  b*", 2, "*", "a * b*"),   // space-padded content
        ("a b**", 2, "*", "a *b**"),   // first star of a bold pair waits
    ] {
        let (editor, cx) = open(cx, "");
        type_chars(cx, src);
        caret_at(&editor, cx, 0, offset);
        type_chars(cx, typed);
        assert_eq!(leaf_text(&editor, cx, 0), want, "{src}");
    }
    let (editor, cx) = open(cx, "`a b*`");
    caret_at(&editor, cx, 0, 2);
    type_chars(cx, "*");
    assert_eq!(source(&editor, cx), "`a *b*`", "inside inline code");
}

fn open_with_surfaces<'a>(
    cx: &'a mut TestAppContext,
    source: &str,
) -> (Entity<BlockEditorState>, &'a mut VisualTestContext) {
    cx.update(crate::init_for_tests);
    let source = source.to_string();
    let (root, cx) = cx.add_window_view(move |window, cx| {
        Root(cx.new(|cx| {
            BlockEditorState::new(window, cx)
                .with_markdown_extensions(crate::Extensions::default())
                .with_source(&source)
        }))
    });
    let editor = root.read_with(cx, |root, _| root.0.clone());
    cx.update(|window, cx| {
        let focus = editor.read(cx).focus_handle.clone();
        window.focus(&focus, cx);
    });
    draw(cx);
    (editor, cx)
}

#[gpui::test]
fn a_click_on_the_chevron_opens_and_closes_a_toggle(cx: &mut TestAppContext) {
    let src = "<details>\n<summary>Title</summary>\n\nbody\n\n</details>\n\nafter";
    let (editor, cx) = open_with_surfaces(cx, src);
    let summary = editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().next().unwrap().id();
        let f = e.frame.borrow();
        f.leaf(id).unwrap().bounds()
    });
    // The summary sits past the gutter, which holds the chevron.
    assert!(summary.left() > px(12.));
    let chevron = gpui::point(summary.left() - px(10.), summary.top() + px(4.));
    assert!(editor.read_with(cx, |e, _| e.toggle_chevron_at(chevron, false).is_some()));
    cx.simulate_mouse_down(chevron, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(chevron, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert!(source(&editor, cx).starts_with("<details open>"));
    assert_eq!(
        editor.read_with(cx, |e, _| e.model().document().leaves().count()),
        3
    );
    // Its body is drawn now, below the summary and level with it.
    let body = editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().nth(1).unwrap().id();
        e.frame.borrow().leaf(id).unwrap().bounds()
    });
    assert!(body.top() > summary.bottom() - px(1.));
    assert!((body.left() - summary.left()).abs() < px(1.));
    cx.simulate_mouse_down(chevron, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(chevron, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert_eq!(source(&editor, cx), src);
    keys(cx, "M-z");
    assert!(source(&editor, cx).starts_with("<details open>"));
}

#[gpui::test]
fn a_callout_is_drawn_in_its_surface(cx: &mut TestAppContext) {
    let (editor, cx) = open_with_surfaces(cx, "plain\n\n> [!WARNING]\n> careful");
    let (plain, inside) = editor.read_with(cx, |e, _| {
        let f = e.frame.borrow();
        let ids: Vec<_> = e.model().document().leaves().map(|l| l.id()).collect();
        (
            f.leaf(ids[0]).unwrap().bounds(),
            f.leaf(ids[1]).unwrap().bounds(),
        )
    });
    // The callout's box pads its text in from the plain paragraph's edge.
    assert!(inside.left() > plain.left() + px(8.));
}

#[gpui::test]
fn a_host_handle_drags_any_top_level_block(cx: &mut TestAppContext) {
    let src = "first\n\nsecond\n\n- third";
    let (editor, cx) = open(cx, src);
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    assert_eq!(blocks.len(), 3);
    let (list, list_bounds) = blocks[2];
    let start = gpui::point(list_bounds.left() + px(2.), list_bounds.center().y);
    editor.update(cx, |e, _| e.begin_block_drag(list, start));
    let over = gpui::point(start.x, blocks[0].1.center().y - px(2.));
    cx.simulate_mouse_move(over, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    assert_eq!(
        editor.read_with(cx, |e, _| e.block_drag.and_then(|d| d.drop)),
        Some(0)
    );
    cx.simulate_mouse_up(over, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert_eq!(source(&editor, cx), "- third\n\nfirst\n\nsecond");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), src);
}

/// A press on a code block's edge handle that moves less than the drag's 4 points is the
/// handle's: it doesn't start a text selection.
#[gpui::test]
fn a_small_move_from_an_edge_handle_selects_nothing(cx: &mut TestAppContext) {
    let src = "first\n\n## second\n\n```\none\ntwo\n```\n\nfourth";
    let (editor, cx) = open(cx, src);
    let b = top_bounds(&editor, cx);
    let start = gpui::point(b[2].left() - px(4.), b[2].center().y);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    draw(cx);
    let pressed = editor.read_with(cx, |e, _| e.selection().clone());
    cx.simulate_mouse_move(
        // Across the line between the code's two lines, still short of the drag's 4 points.
        start + gpui::point(px(0.), px(3.)),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    draw(cx);
    assert_eq!(editor.read_with(cx, |e, _| e.selection().clone()), pressed);
    assert!(!editor.read_with(cx, |e, _| e.is_dragging_block()));
    cx.simulate_mouse_up(start, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert_eq!(source(&editor, cx), src);
}

/// Escape during a block drag (gpui-dnd's) puts the blocks back and is the drag's alone: the
/// editor's own Escape (select the block) doesn't also run, so the selection stays as it was,
/// and the release after it drops nothing.
#[gpui::test]
fn escape_during_a_block_drag_puts_it_back_and_leaves_the_selection(cx: &mut TestAppContext) {
    let src = "first\n\nsecond\n\n- third";
    let (editor, cx) = open(cx, src);
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    let (list, list_bounds) = blocks[2];
    let start = gpui::point(list_bounds.left() + px(2.), list_bounds.center().y);
    editor.update(cx, |e, _| e.begin_block_drag(list, start));
    let over = gpui::point(start.x, blocks[0].1.center().y - px(2.));
    cx.simulate_mouse_move(over, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    assert!(editor.read_with(cx, |e, _| e.is_dragging_block()));
    let selected = editor.read_with(cx, |e, _| e.selection().clone());
    keys(cx, "escape");
    draw(cx);
    assert!(
        !editor.read_with(cx, |e, _| e.is_dragging_block()),
        "Escape put the block back"
    );
    assert_eq!(
        editor.read_with(cx, |e, _| e.selection().clone()),
        selected,
        "and selected nothing else"
    );
    cx.simulate_mouse_up(over, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert_eq!(
        source(&editor, cx),
        src,
        "the release after it drops nothing"
    );
}

/// A block let go outside the editor (over the window's edge, past its blocks) drops where the
/// pointer is, as gpui-dnd's target catches its drag anywhere in the window.
#[gpui::test]
fn a_block_let_go_past_the_editor_still_drops(cx: &mut TestAppContext) {
    let src = "first\n\nsecond\n\n- third";
    let (editor, cx) = open(cx, src);
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    let (list, list_bounds) = blocks[2];
    let start = gpui::point(list_bounds.left() + px(2.), list_bounds.center().y);
    editor.update(cx, |e, _| e.begin_block_drag(list, start));
    // Above the first block, and above the window.
    let above = gpui::point(start.x, px(-40.));
    cx.simulate_mouse_move(
        gpui::point(start.x, blocks[0].1.center().y - px(2.)),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    cx.simulate_mouse_move(above, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    cx.simulate_mouse_up(above, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert_eq!(source(&editor, cx), "- third\n\nfirst\n\nsecond");
}

#[gpui::test]
fn a_host_handle_drags_a_selected_run_together(cx: &mut TestAppContext) {
    let src = "first\n\nsecond\n\nthird\n\nfourth";
    let (editor, cx) = open(cx, src);
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    assert_eq!(blocks.len(), 4);
    let (first, second) = (blocks[0].0, blocks[1].0);
    let run = BlockSelection::Blocks {
        anchor: first,
        head: second,
    };
    editor.update(cx, |e, _| e.model.set_selection(run.clone()).unwrap());
    // Pressing the second of the selected blocks drags both.
    let start = gpui::point(blocks[1].1.left() + px(2.), blocks[1].1.center().y);
    editor.update(cx, |e, _| e.begin_block_drag(second, start));
    let over = gpui::point(start.x, blocks[2].1.center().y + px(2.));
    cx.simulate_mouse_move(over, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    assert_eq!(
        editor.read_with(cx, |e, _| e.block_drag.and_then(|d| d.drop)),
        Some(3)
    );
    assert_eq!(editor.read_with(cx, |e, _| e.selection().clone()), run);
    cx.simulate_mouse_up(over, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert_eq!(source(&editor, cx), "third\n\nfirst\n\nsecond\n\nfourth");
    assert_eq!(editor.read_with(cx, |e, _| e.selection().clone()), run);
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), src);
}

#[gpui::test]
fn a_press_outside_the_selected_run_drags_one_block(cx: &mut TestAppContext) {
    let src = "first\n\nsecond\n\nthird\n\nfourth";
    let (editor, cx) = open(cx, src);
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    let (first, second, fourth) = (blocks[0].0, blocks[1].0, blocks[3].0);
    editor.update(cx, |e, _| {
        e.model
            .set_selection(BlockSelection::Blocks {
                anchor: first,
                head: second,
            })
            .unwrap()
    });
    let start = gpui::point(blocks[3].1.left() + px(2.), blocks[3].1.center().y);
    editor.update(cx, |e, _| e.begin_block_drag(fourth, start));
    let over = gpui::point(start.x, blocks[0].1.center().y - px(2.));
    cx.simulate_mouse_move(over, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    assert_eq!(
        editor.read_with(cx, |e, _| e.block_drag.and_then(|d| d.drop)),
        Some(0)
    );
    cx.simulate_mouse_up(over, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert_eq!(source(&editor, cx), "fourth\n\nfirst\n\nsecond\n\nthird");
    assert_eq!(
        editor.read_with(cx, |e, _| e.selection().clone()),
        BlockSelection::Blocks {
            anchor: fourth,
            head: fourth
        }
    );
}

#[gpui::test]
fn caret_bounds_follow_the_caret(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "abc\n\ndef");
    caret_at(&editor, cx, 1, 0);
    draw(cx);
    let second = editor.read_with(cx, |e, _| e.caret_bounds()).unwrap();
    caret_at(&editor, cx, 0, 3);
    draw(cx);
    let first = editor.read_with(cx, |e, _| e.caret_bounds()).unwrap();
    assert!(first.top() < second.top());
    assert!(first.left() > second.left());
}

#[gpui::test]
fn an_emptied_callout_stays_until_one_more_backspace(cx: &mut TestAppContext) {
    let (editor, cx) = open_with_surfaces(cx, "> [!NOTE]\n> a\n\nafter");
    caret_at(&editor, cx, 0, 1);
    keys(cx, "backspace");
    draw(cx);
    let kinds = |editor: &Entity<BlockEditorState>, cx: &mut VisualTestContext| {
        editor.read_with(cx, |e, _| {
            e.model()
                .document()
                .root()
                .children()
                .map(|b| b.kind())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(
        kinds(&editor, cx),
        [BlockKind::Callout, BlockKind::Paragraph]
    );
    // Still drawn: its box, and the caret on its empty line.
    let caret = editor.read_with(cx, |e, _| e.caret_bounds());
    assert!(caret.is_some(), "the caret is on the callout's empty line");
    assert_eq!(source(&editor, cx), "> [!NOTE]\n\nafter");
    keys(cx, "backspace");
    draw(cx);
    assert_eq!(
        kinds(&editor, cx),
        [BlockKind::Paragraph, BlockKind::Paragraph]
    );
    assert_eq!(source(&editor, cx), "\n\nafter");
}

#[gpui::test]
fn an_emptied_toggle_summary_stays_drawn(cx: &mut TestAppContext) {
    let (editor, cx) =
        open_with_surfaces(cx, "<details>\n<summary>a</summary>\n\nbody\n\n</details>");
    caret_at(&editor, cx, 0, 1);
    keys(cx, "backspace");
    draw(cx);
    assert!(editor.read_with(cx, |e, _| e.caret_bounds()).is_some());
    assert!(source(&editor, cx).starts_with("<details>\n<summary></summary>"));
}

#[gpui::test]
fn arrows_leave_a_selected_closed_toggle(cx: &mut TestAppContext) {
    let src = "a\n\n<details>\n<summary>Title</summary>\n\nhidden\n\n</details>\n\nz";
    let (editor, cx) = open_with_surfaces(cx, src);
    editor.update(cx, |e, cx| {
        let toggle = e.model().document().root().children().nth(1).unwrap().id();
        e.set_selection(
            BlockSelection::Blocks {
                anchor: toggle,
                head: toggle,
            },
            cx,
        )
        .unwrap();
    });
    keys(cx, "right");
    let caret = editor.read_with(cx, |e, _| e.model().caret());
    let summary = editor.read_with(cx, |e, _| {
        e.model().document().leaves().nth(1).unwrap().id()
    });
    assert_eq!(caret, Some(BlockPosition::new(summary, 5)));
}

#[gpui::test]
fn a_read_only_toggle_still_opens_and_closes(cx: &mut TestAppContext) {
    let src = "<details>\n<summary>Title</summary>\n\nbody\n\n</details>\n\nafter";
    let (editor, cx) = open_with_surfaces(cx, src);
    editor.update(cx, |e, cx| e.set_readonly(true, cx));
    let changed = events(&editor, cx);
    let summary = editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().next().unwrap().id();
        e.frame.borrow().leaf(id).unwrap().bounds()
    });
    let chevron = gpui::point(summary.left() - px(10.), summary.top() + px(4.));
    cx.simulate_mouse_down(chevron, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(chevron, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert!(source(&editor, cx).starts_with("<details open>"));
    assert_eq!(
        editor.read_with(cx, |e, _| e.model().document().leaves().count()),
        3
    );
    // View state: nothing to undo, and the host is not told of an edit.
    assert!(!editor.read_with(cx, |e, _| e.model().can_undo()));
    assert_eq!(*changed.borrow(), 0);
    cx.simulate_mouse_down(chevron, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(chevron, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert_eq!(source(&editor, cx), src);
}

fn open_scrolled<'a>(
    cx: &'a mut TestAppContext,
    source: &str,
) -> (
    Entity<BlockEditorState>,
    gpui::ScrollHandle,
    &'a mut VisualTestContext,
) {
    cx.update(crate::init_for_tests);
    let source = source.to_string();
    let handle = gpui::ScrollHandle::new();
    let scroll = handle.clone();
    let (root, cx) = cx.add_window_view(move |window, cx| {
        let editor = cx.new(|cx| {
            let mut state = BlockEditorState::new(window, cx).with_source(&source);
            state.set_scroll_handle(scroll.clone());
            state
        });
        Scrolled(editor, scroll)
    });
    let editor = root.read_with(cx, |root, _| root.0.clone());
    draw(cx);
    draw(cx);
    (editor, handle, cx)
}

#[gpui::test]
fn scrolling_during_a_drag_drops_where_the_pointer_is_in_the_document(cx: &mut TestAppContext) {
    let src: Vec<String> = (0..30).map(|i| format!("p{i}")).collect();
    let (editor, handle, cx) = open_scrolled(cx, &src.join("\n\n"));
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    let pitch = blocks[1].1.top() - blocks[0].1.top();
    let (block, bounds) = blocks[2];
    let start = gpui::point(bounds.left() + px(2.), bounds.center().y);
    editor.update(cx, |e, _| e.begin_block_drag(block, start));
    let held = gpui::point(start.x, start.y + px(5.));
    cx.simulate_mouse_move(held, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    // Ten blocks scroll by under a pointer held still.
    handle.set_offset(gpui::point(px(0.), -pitch * 10.));
    draw(cx);
    draw(cx);
    cx.simulate_mouse_up(held, MouseButton::Left, Modifiers::none());
    draw(cx);
    let mut want = src.clone();
    let moved = want.remove(2);
    want.insert(12, moved);
    assert_eq!(source(&editor, cx), want.join("\n\n"));
}

#[gpui::test]
fn an_edit_during_a_drag_cancels_it(cx: &mut TestAppContext) {
    let src = "first\n\nsecond\n\nthird";
    let (editor, cx) = open(cx, src);
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    let (block, bounds) = blocks[2];
    let start = gpui::point(bounds.left() + px(2.), bounds.center().y);
    editor.update(cx, |e, _| e.begin_block_drag(block, start));
    let over = gpui::point(start.x, blocks[0].1.center().y - px(2.));
    cx.simulate_mouse_move(over, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    editor.update(cx, |e, cx| {
        let _ = e.set_source("one\n\ntwo\n\nthree", cx);
    });
    draw(cx);
    assert!(editor.read_with(cx, |e, _| e.block_drag.is_none()));
    cx.simulate_mouse_up(over, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert_eq!(source(&editor, cx), "one\n\ntwo\n\nthree");
}

#[gpui::test]
fn a_callout_holding_only_spaces_stays_drawn(cx: &mut TestAppContext) {
    let (editor, cx) = open_with_surfaces(cx, "> [!NOTE]\n> a\n\nafter");
    caret_at(&editor, cx, 0, 1);
    keys(cx, "backspace");
    type_text(cx, "  ");
    draw(cx);
    // gpui-kit draws nothing for a line of spaces, so the editor draws one more,
    // zero-width, character after them.
    let drawn = editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().next().unwrap().id();
        e.frame.borrow().leaf(id).is_some()
    });
    assert!(drawn, "the callout's line is laid out");
    assert!(editor.read_with(cx, |e, _| e.caret_bounds()).is_some());
    // That character is only drawn: the model, the saved Markdown, the
    // accessible value and a copy never see it.
    assert_eq!(leaf_text(&editor, cx, 0), "  ");
    assert!(!source(&editor, cx).contains('\u{200B}'));
    assert!(
        !editor
            .read_with(cx, |e, _| e.accessible_value())
            .contains('\u{200B}')
    );
    keys(cx, "M-a M-c");
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert!(!copied.contains('\u{200B}'), "{copied:?}");
    // Typing goes on after the spaces, where the caret is drawn.
    caret_at(&editor, cx, 0, 2);
    type_text(cx, "x");
    assert!(source(&editor, cx).starts_with("> [!NOTE]\n>   x"));
}

#[gpui::test]
fn the_chevron_takes_clicks_only_in_the_gutter_it_draws(cx: &mut TestAppContext) {
    let src = "<details>\n<summary>Title</summary>\n\nbody\n\n</details>";
    let (editor, cx) = open_with_surfaces(cx, src);
    let (summary, gutter) = editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().next().unwrap().id();
        let f = e.frame.borrow();
        (
            f.leaf(id).unwrap().bounds(),
            f.rem_size * crate::surfaces::TOGGLE_GUTTER_REMS,
        )
    });
    let y = summary.top() + px(4.);
    let inside = gpui::point(summary.left() - gutter + px(2.), y);
    let outside = gpui::point(summary.left() - gutter - px(2.), y);
    assert!(editor.read_with(cx, |e, _| e.toggle_chevron_at(inside, false).is_some()));
    assert!(editor.read_with(cx, |e, _| e.toggle_chevron_at(outside, false).is_none()));
    // By touch, a finger's target: further out into the margin and above and below the line,
    // never into the text.
    let line = editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().next().unwrap().id();
        e.frame.borrow().leaf(id).unwrap().line_height()
    });
    let middle = summary.top() + line / 2.;
    for (x, y, touched) in [
        (summary.left() - px(40.), middle, true),
        (summary.left() - px(4.), middle + px(20.), true),
        (summary.left() - px(4.), middle - px(20.), true),
        (summary.left() - px(46.), middle, false),
        (summary.left() + px(2.), middle, false),
    ] {
        let at = gpui::point(x, y);
        assert_eq!(
            editor.read_with(cx, |e, _| e.toggle_chevron_at(at, true).is_some()),
            touched,
            "{at:?}"
        );
    }
}

#[gpui::test]
fn a_to_dos_box_is_a_fingers_target_by_touch(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "- [ ] Buy milk");
    let text = editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().next().unwrap().id();
        e.frame.borrow().leaf(id).unwrap().bounds()
    });
    let wide = gpui::point(text.left() - px(40.), text.top() + px(14.));
    assert!(editor.read_with(cx, |e, _| e.task_checkbox_at(wide, false).is_none()));
    assert!(editor.read_with(cx, |e, _| e.task_checkbox_at(wide, true).is_some()));
    let inside = gpui::point(text.left() + px(2.), text.top() + px(14.));
    assert!(editor.read_with(cx, |e, _| e.task_checkbox_at(inside, true).is_none()));
}

#[gpui::test]
fn blocks_with_no_text_report_where_they_were_drawn(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "first\n\n---\n\n<div>widget</div>\n\nlast");
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    let ids: Vec<_> = editor.read_with(cx, |e, _| {
        e.model()
            .document()
            .root()
            .children()
            .map(|b| b.id())
            .collect()
    });
    assert_eq!(blocks.iter().map(|(id, _)| *id).collect::<Vec<_>>(), ids);
    // In document order down the page, each with some height.
    for pair in blocks.windows(2) {
        assert!(pair[0].1.top() < pair[1].1.top(), "{blocks:?}");
    }
    assert!(blocks.iter().all(|(_, b)| b.size.height > px(0.)));
    // A host handle drags the rule like any other block.
    let (rule, bounds) = blocks[1];
    let start = gpui::point(bounds.left() + px(2.), bounds.center().y);
    editor.update(cx, |e, _| e.begin_block_drag(rule, start));
    let over = gpui::point(start.x, blocks[3].1.bottom() + px(10.));
    cx.simulate_mouse_move(over, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    cx.simulate_mouse_up(over, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert_eq!(
        source(&editor, cx),
        "first\n\n<div>widget</div>\n\nlast\n\n---"
    );
}

/// The middle of the caret box at `offset` in the first leaf.
fn point_at(
    editor: &Entity<BlockEditorState>,
    cx: &mut VisualTestContext,
    offset: usize,
) -> gpui::Point<Pixels> {
    editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().next().unwrap().id();
        e.position_bounds(BlockPosition::new(id, offset))
            .expect("laid out")
            .center()
    })
}

fn text_selection(editor: &Entity<BlockEditorState>, cx: &VisualTestContext) -> (usize, usize) {
    editor.read_with(cx, |e, _| match e.selection() {
        BlockSelection::Text { anchor, head } => (anchor.offset, head.offset),
        other => panic!("{other:?}"),
    })
}

#[gpui::test]
fn positions_and_their_bounds_agree(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "hello world");
    for offset in [0, 3, 6, 11] {
        let at = point_at(&editor, cx, offset);
        let pos = editor.read_with(cx, |e, _| e.position_at(at)).unwrap();
        assert_eq!(pos.offset, offset);
    }
}

#[gpui::test]
fn a_touch_tap_puts_the_caret_there(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "hello world");
    caret_at(&editor, cx, 0, 0);
    draw(cx);
    let at = point_at(&editor, cx, 8);
    for phase in [gpui::TouchPhase::Started, gpui::TouchPhase::Ended] {
        cx.simulate_event(gpui::TouchEvent {
            id: gpui::TouchId(1),
            phase,
            position: at,
            predicted_position: None,
            force: None,
        });
    }
    draw(cx);
    assert_eq!(text_selection(&editor, cx), (8, 8));
    assert!(cx.update(|window, cx| editor.read(cx).focus_handle.is_focused(window)));
}

#[gpui::test]
fn a_long_press_selects_a_word_and_moving_extends_it(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "hello world");
    let start = point_at(&editor, cx, 8);
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: start,
        position: start,
    });
    draw(cx);
    assert_eq!(
        text_selection(&editor, cx),
        (6, 11),
        "the word under the finger"
    );
    let back = point_at(&editor, cx, 2);
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Moved,
        start_position: start,
        position: back,
    });
    draw(cx);
    assert_eq!(text_selection(&editor, cx), (6, 2));
    assert!(!editor.read_with(cx, |e, _| e.is_dragging_block()));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Ended,
        start_position: start,
        position: back,
    });
    assert_eq!(source(&editor, cx), "hello world");
}

#[gpui::test]
fn a_long_press_off_the_text_and_a_move_lift_its_block(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "hi\n\nnext");
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    let press = |start, phase, position, cx: &mut VisualTestContext| {
        cx.simulate_event(gpui::LongPressEvent {
            phase,
            start_position: start,
            position,
        });
        draw(cx);
    };
    // Past the end of a short line: off the text.
    let start = gpui::point(blocks[0].1.left() + px(200.), blocks[0].1.center().y);
    press(start, gpui::TouchPhase::Started, start, cx);
    // A tremor: nothing lifts.
    press(
        start,
        gpui::TouchPhase::Moved,
        start + gpui::point(px(3.), px(3.)),
        cx,
    );
    assert!(!editor.read_with(cx, |e, _| e.is_dragging_block()));
    let below = gpui::point(start.x, blocks[1].1.center().y + px(4.));
    press(start, gpui::TouchPhase::Moved, below, cx);
    assert!(editor.read_with(cx, |e, _| e.is_dragging_block()));
    press(start, gpui::TouchPhase::Ended, below, cx);
    assert!(!editor.read_with(cx, |e, _| e.is_dragging_block()));
    assert_eq!(source(&editor, cx), "next\n\nhi");
    // Cancelled by the system: back where it was, nothing moved.
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    let start = gpui::point(blocks[0].1.left() + px(200.), blocks[0].1.center().y);
    let below = gpui::point(start.x, blocks[1].1.center().y + px(4.));
    press(start, gpui::TouchPhase::Started, start, cx);
    press(start, gpui::TouchPhase::Moved, below, cx);
    press(start, gpui::TouchPhase::Cancelled, below, cx);
    assert!(!editor.read_with(cx, |e, _| e.is_dragging_block()));
    assert_eq!(source(&editor, cx), "next\n\nhi");
}

#[gpui::test]
fn a_read_only_document_takes_no_text_input(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;
    let (editor, cx) = open(cx, "ab");
    let accepts = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| editor.update(cx, |e, cx| e.accepts_text_input(window, cx)))
    };
    assert!(accepts(cx));
    editor.update(cx, |e, cx| e.set_readonly(true, cx));
    assert!(!accepts(cx));
}

#[gpui::test]
fn pictures_load_through_the_hosts_loader(cx: &mut TestAppContext) {
    use std::sync::{Arc, Mutex};
    cx.update(crate::init_for_tests);
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = asked.clone();
    let source: crate::ImageSourceFn = Arc::new(move |uri: &gpui::SharedUri| {
        seen.lock().unwrap().push(uri.to_string());
        gpui::ImageSource::Image(Arc::new(gpui::Image::from_bytes(
            gpui::ImageFormat::Svg,
            b"<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'/>".to_vec(),
        )))
    });
    let (root, cx) = cx.add_window_view(move |window, cx| {
        Root(cx.new(|cx| {
            BlockEditorState::new(window, cx)
                .with_image_source(source)
                .with_source("Before ![a picture](https://example.test/p.png) after")
        }))
    });
    draw(cx);
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .any(|u| u == "https://example.test/p.png"),
        "{:?}",
        asked.lock().unwrap()
    );
    // Cleared, the loader isn't asked again.
    let editor = root.read_with(cx, |root, _| root.0.clone());
    editor.update(cx, |e, cx| e.set_image_source(None, cx));
    asked.lock().unwrap().clear();
    draw(cx);
    assert!(asked.lock().unwrap().is_empty());
}

/// A picture wider than the page is narrowed to it, keeping its ratio.
#[gpui::test]
fn a_wide_picture_is_narrowed_to_the_page(cx: &mut TestAppContext) {
    use std::sync::Arc;
    cx.update(crate::init_for_tests);
    let source: crate::ImageSourceFn = Arc::new(|_: &gpui::SharedUri| {
        gpui::ImageSource::Image(Arc::new(gpui::Image::from_bytes(
            gpui::ImageFormat::Svg,
            b"<svg xmlns='http://www.w3.org/2000/svg' width='8000' height='2000'/>".to_vec(),
        )))
    });
    let (root, cx) = cx.add_window_view(move |window, cx| {
        Root(cx.new(|cx| {
            BlockEditorState::new(window, cx)
                .with_image_source(source)
                .with_source("![wide](w.png)")
        }))
    });
    // The first frame starts the load; the next draws it at its size.
    draw(cx);
    draw(cx);
    let editor = root.read_with(cx, |root, _| root.0.clone());
    let bounds = editor.read_with(cx, |e, _| {
        let id = e.model().document().leaves().next().unwrap().id();
        e.frame.borrow().leaf(id).unwrap().bounds()
    });
    let (w, h) = (bounds.size.width, bounds.size.height);
    assert!(
        w < px(8000.),
        "the page is narrower than the picture: {bounds:?}"
    );
    assert!(
        (h - w / 4.).abs() < px(1.),
        "4:1 at the page's width: {bounds:?}"
    );
}

/// The text the selection covers, as `(leaf index, start, end)`.
fn selected(editor: &Entity<BlockEditorState>, cx: &VisualTestContext) -> (usize, usize, usize) {
    editor.read_with(cx, |e, _| {
        let BlockSelection::Text { anchor, head } = e.model().selection().clone() else {
            panic!("not a text selection");
        };
        let leaf = e
            .model()
            .document()
            .leaves()
            .position(|l| l.id() == anchor.block)
            .unwrap();
        (leaf, anchor.offset, head.offset)
    })
}

/// Finding selects the first match at or after the caret, steps through every match (code and
/// table cells too), wraps at both ends, and follows edits.
#[gpui::test]
fn find_steps_through_the_page_from_the_caret(cx: &mut TestAppContext) {
    let (editor, cx) = open(
        cx,
        "Plan one\n\n```\nplan()\n```\n\n| a | b |\n| --- | --- |\n| PLAN | x |\n\nlast plan",
    );
    draw(cx);
    // Leaves: "Plan one", the code, the cells a, b, PLAN, x, "last plan".
    caret_at(&editor, cx, 1, 2);
    editor.update(cx, |e, cx| e.find("plan", false, cx));
    let count = |cx: &VisualTestContext| editor.read_with(cx, |e, _| e.find_matches().0.len());
    assert_eq!(count(cx), 4);
    assert_eq!(
        selected(&editor, cx),
        (4, 0, 4),
        "the cell after the caret's match"
    );
    editor.update(cx, |e, cx| e.find_next(cx));
    assert_eq!(selected(&editor, cx), (6, 5, 9));
    editor.update(cx, |e, cx| e.find_next(cx));
    assert_eq!(
        selected(&editor, cx),
        (0, 0, 4),
        "past the last, back to the first"
    );
    editor.update(cx, |e, cx| e.find_previous(cx));
    assert_eq!(
        selected(&editor, cx),
        (6, 5, 9),
        "before the first, back to the last"
    );
    // Case: only exact matches when asked.
    editor.update(cx, |e, cx| e.find("plan", true, cx));
    assert_eq!(count(cx), 2);
    // An edit adding a match is found.
    caret_at(&editor, cx, 0, 8);
    type_text(cx, " plan");
    assert_eq!(count(cx), 3);
    // Cleared, nothing is shown.
    editor.update(cx, |e, cx| e.clear_find(cx));
    assert_eq!(count(cx), 0);
}

/// Replacing one match keeps its marks and moves on; replacing all is one undo step; a
/// read-only editor replaces nothing.
#[gpui::test]
fn replace_one_then_all(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "a **cat** sat\n\nthe cat and the cat");
    draw(cx);
    caret_at(&editor, cx, 0, 0);
    editor.update(cx, |e, cx| e.find("cat", false, cx));
    assert!(editor.update(cx, |e, cx| e.replace_match("dog", cx)));
    assert_eq!(
        source(&editor, cx),
        "a **dog** sat\n\nthe cat and the cat",
        "the marks stay"
    );
    assert_eq!(selected(&editor, cx), (1, 4, 7), "on to the next");
    let n = editor.update(cx, |e, cx| e.replace_all_matches("cow", cx));
    assert_eq!(n, 2);
    assert_eq!(source(&editor, cx), "a **dog** sat\n\nthe cow and the cow");
    keys(cx, "M-z");
    assert_eq!(
        source(&editor, cx),
        "a **dog** sat\n\nthe cat and the cat",
        "replacing all undoes in one go"
    );
    editor.update(cx, |e, cx| {
        e.set_readonly(true, cx);
        e.find("cat", false, cx);
    });
    assert!(!editor.update(cx, |e, cx| e.replace_match("x", cx)));
    assert_eq!(editor.update(cx, |e, cx| e.replace_all_matches("x", cx)), 0);
    assert_eq!(source(&editor, cx), "a **dog** sat\n\nthe cat and the cat");
}

/// ⌘D (Ctrl+D off macOS) duplicates the caret's block.
#[gpui::test]
fn cmd_d_duplicates_the_caret_block(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "first\n\nsecond");
    caret_at(&editor, cx, 0, 1);
    keys(cx, "M-d");
    assert_eq!(source(&editor, cx), "first\n\nfirst\n\nsecond");
}

/// Drags `block` from its left edge to `to` and lets go there.
fn drag_block(
    editor: &Entity<BlockEditorState>,
    cx: &mut VisualTestContext,
    block: BlockId,
    from: gpui::Point<Pixels>,
    to: gpui::Point<Pixels>,
) {
    editor.update(cx, |e, _| e.begin_block_drag(block, from));
    // Past the threshold first, then to where it drops.
    let nudge = gpui::point(from.x, from.y + px(6.));
    cx.simulate_mouse_move(nudge, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    draw(cx);
}

const ROW: &str = "<!-- columns -->\n\n<!-- column 0.5 -->\n\nleft\n\n<!-- column 0.5 -->\n\nright\n\n<!-- /columns -->";

#[gpui::test]
fn a_block_dragged_straight_down_from_its_edge_reorders_rather_than_making_a_row(
    cx: &mut TestAppContext,
) {
    let (editor, cx) = open(cx, "first\n\nsecond\n\nthird");
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    let (first, b) = blocks[0];
    let from = gpui::point(b.left() + px(2.), b.center().y);
    let to = gpui::point(from.x, blocks[2].1.center().y + px(4.));
    drag_block(&editor, cx, first, from, to);
    assert_eq!(source(&editor, cx), "second\n\nthird\n\nfirst");
}

#[gpui::test]
fn a_block_dropped_on_anothers_side_makes_a_row(cx: &mut TestAppContext) {
    let src = "first\n\nsecond\n\nthird";
    let (editor, cx) = open(cx, src);
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    let (third, b) = blocks[2];
    let from = gpui::point(b.left() + px(2.), b.center().y);
    // The first block's right edge: a vertical line there while dragging.
    let to = gpui::point(blocks[0].1.right() - px(4.), blocks[0].1.center().y);
    editor.update(cx, |e, _| e.begin_block_drag(third, from));
    cx.simulate_mouse_move(
        gpui::point(from.x, from.y + px(6.)),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    draw(cx);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    let line = editor
        .read_with(cx, |e, _| e.drop_line())
        .expect("a drop line");
    assert!(line.size.height > line.size.width, "vertical: {line:?}");
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert_eq!(
        source(&editor, cx),
        "<!-- columns -->\n\n<!-- column 0.5 -->\n\nfirst\n\n<!-- column 0.5 -->\n\nthird\n\n<!-- /columns -->\n\nsecond"
    );
    // One undo step.
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), src);
    // On the left side: the dragged block is the left column.
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    let (third, b) = blocks[2];
    // From a handle in the margin, as the page's grip is.
    let from = gpui::point(b.left() - px(20.), b.center().y);
    let to = gpui::point(blocks[0].1.left() + px(10.), blocks[0].1.center().y);
    drag_block(&editor, cx, third, from, to);
    assert!(
        source(&editor, cx).starts_with("<!-- columns -->\n\n<!-- column 0.5 -->\n\nthird"),
        "{}",
        source(&editor, cx)
    );
}

#[gpui::test]
fn blocks_drop_into_a_row_as_a_new_column_or_into_a_column(cx: &mut TestAppContext) {
    let src = format!("{ROW}\n\nnew\n\nmore");
    let (editor, cx) = open(cx, &src);
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    let (columns, row) = blocks[0];
    let (new, b) = blocks[1];
    let from = gpui::point(b.left() + px(2.), b.center().y);
    // The row's right edge: a third column.
    let to = gpui::point(row.right() - px(4.), row.center().y);
    drag_block(&editor, cx, new, from, to);
    let s = source(&editor, cx);
    assert!(
        s.contains("<!-- column 0.333 -->\n\nnew\n\n<!-- /columns -->"),
        "{s}"
    );
    assert_eq!(s.matches("<!-- column ").count(), 3, "{s}");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), src);
    // Into the left column, below its line.
    let cols = editor.read_with(cx, |e, _| e.children_bounds(columns));
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    let (more, b) = blocks[2];
    let from = gpui::point(b.left() + px(2.), b.center().y);
    let to = gpui::point(cols[0].1.center().x, cols[0].1.bottom() + px(2.));
    drag_block(&editor, cx, more, from, to);
    assert_eq!(
        source(&editor, cx),
        "<!-- columns -->\n\n<!-- column 0.5 -->\n\nleft\n\nmore\n\n<!-- column 0.5 -->\n\nright\n\n<!-- /columns -->\n\nnew"
    );
}

#[gpui::test]
fn a_block_dragged_out_of_a_column_leaves_the_row_in_shape(cx: &mut TestAppContext) {
    let src = format!("top\n\n{ROW}");
    let (editor, cx) = open(cx, &src);
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    let columns = blocks[1].0;
    let cols = editor.read_with(cx, |e, _| e.children_bounds(columns));
    let right_column = cols[1].0;
    let right = editor.read_with(cx, |e, _| e.children_bounds(right_column))[0];
    let from = gpui::point(right.1.left() + px(2.), right.1.center().y);
    // Above the first block: out to the top level; the row is left with one column, which
    // unwraps.
    let to = gpui::point(blocks[0].1.center().x, blocks[0].1.top() - px(2.));
    drag_block(&editor, cx, right.0, from, to);
    assert_eq!(source(&editor, cx), "right\n\ntop\n\nleft");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), src);
}

#[gpui::test]
fn a_selected_run_drops_beside_as_one_column_and_columns_never_nest(cx: &mut TestAppContext) {
    let src = "a\n\nb\n\nc";
    let (editor, cx) = open(cx, src);
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    let run = BlockSelection::Blocks {
        anchor: blocks[1].0,
        head: blocks[2].0,
    };
    editor.update(cx, |e, _| e.model.set_selection(run).unwrap());
    let from = gpui::point(blocks[1].1.left() + px(2.), blocks[1].1.center().y);
    let to = gpui::point(blocks[0].1.right() - px(4.), blocks[0].1.center().y);
    drag_block(&editor, cx, blocks[1].0, from, to);
    assert_eq!(
        source(&editor, cx),
        "<!-- columns -->\n\n<!-- column 0.5 -->\n\na\n\n<!-- column 0.5 -->\n\nb\n\nc\n\n<!-- /columns -->"
    );
    // A whole row dragged onto another block's side: no row in a row, so no side drop.
    let (editor, cx) = open(cx, &format!("x\n\n{ROW}"));
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    let (row, b) = blocks[1];
    let from = gpui::point(b.left() + px(2.), b.center().y);
    editor.update(cx, |e, _| e.begin_block_drag(row, from));
    cx.simulate_mouse_move(
        gpui::point(from.x, from.y + px(6.)),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    draw(cx);
    let to = gpui::point(blocks[0].1.right() - px(4.), blocks[0].1.center().y);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    assert_eq!(editor.read_with(cx, |e, _| e.drop_line()), None);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert_eq!(
        editor.read_with(cx, |e, _| e.model.doc.check_invariants()),
        Ok(())
    );
}

#[gpui::test]
fn a_long_press_beside_a_line_in_a_column_lifts_that_block(cx: &mut TestAppContext) {
    let src = format!("top\n\n{ROW}");
    let (editor, cx) = open(cx, &src);
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    let columns = blocks[1].0;
    let cols = editor.read_with(cx, |e, _| e.children_bounds(columns));
    let right = editor.read_with(cx, |e, _| e.children_bounds(cols[1].0))[0].1;
    // Past the end of "right": off the text, in the right column.
    let start = gpui::point(right.left() + px(120.), right.center().y);
    let to = gpui::point(blocks[0].1.center().x, blocks[0].1.top() - px(2.));
    for (phase, at) in [
        (gpui::TouchPhase::Started, start),
        (gpui::TouchPhase::Moved, to),
        (gpui::TouchPhase::Ended, to),
    ] {
        cx.simulate_event(gpui::LongPressEvent {
            phase,
            start_position: start,
            position: at,
        });
        draw(cx);
    }
    assert_eq!(source(&editor, cx), "right\n\ntop\n\nleft");
}

// ---- Moving blocks by keyboard (gpui-dnd's keyboard drag) ---------------------------------

fn said(cx: &mut VisualTestContext) -> String {
    cx.update(|window, cx| gpui_dnd::announcement(window, cx))
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// Selects the top-level blocks `first..=last` (by index) whole.
fn select_top(
    editor: &Entity<BlockEditorState>,
    cx: &mut VisualTestContext,
    first: usize,
    last: usize,
) {
    let blocks = editor.read_with(cx, |e, _| e.top_level_blocks());
    editor.update(cx, |e, _| {
        e.model
            .set_selection(BlockSelection::Blocks {
                anchor: blocks[first].0,
                head: blocks[last].0,
            })
            .unwrap()
    });
    draw(cx);
}

#[gpui::test]
fn space_picks_selected_blocks_up_and_the_arrows_move_them_said_at_each_step(
    cx: &mut TestAppContext,
) {
    let src = "first\n\nsecond\n\nthird";
    let (editor, cx) = open(cx, src);
    select_top(&editor, cx, 0, 0);
    keys(cx, "space");
    draw(cx);
    assert!(editor.read_with(cx, |e, _| e.is_dragging_block()));
    assert_eq!(
        said(cx),
        "Picked up Paragraph first. Arrow keys move it, Space drops it, Escape cancels."
    );
    keys(cx, "down");
    assert_eq!(said(cx), "Paragraph first, below Paragraph second, 2 of 3");
    keys(cx, "down");
    assert_eq!(said(cx), "Paragraph first, below Paragraph third, 3 of 3");
    keys(cx, "space");
    draw(cx);
    assert_eq!(said(cx), "Paragraph first, moved below Paragraph third");
    assert!(!editor.read_with(cx, |e, _| e.is_dragging_block()));
    assert_eq!(source(&editor, cx), "second\n\nthird\n\nfirst");
    keys(cx, "M-z");
    assert_eq!(source(&editor, cx), src, "one undo step");
}

#[gpui::test]
fn a_keyboard_move_to_the_top_says_so(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "first\n\nsecond\n\nthird");
    select_top(&editor, cx, 2, 2);
    keys(cx, "space");
    draw(cx);
    keys(cx, "up");
    keys(cx, "up");
    assert_eq!(said(cx), "Paragraph third, at the top, 1 of 3");
    keys(cx, "enter");
    draw(cx);
    assert_eq!(said(cx), "Paragraph third, moved to the top");
    assert_eq!(source(&editor, cx), "third\n\nfirst\n\nsecond");
}

#[gpui::test]
fn escape_puts_keyboard_picked_blocks_back(cx: &mut TestAppContext) {
    let src = "first\n\nsecond\n\nthird";
    let (editor, cx) = open(cx, src);
    select_top(&editor, cx, 0, 1);
    keys(cx, "space");
    draw(cx);
    assert_eq!(
        said(cx),
        "Picked up 2 blocks. Arrow keys move them, Space drops them, Escape cancels."
    );
    keys(cx, "down");
    assert_eq!(said(cx), "2 blocks, below Paragraph third, 2 of 2");
    keys(cx, "escape");
    draw(cx);
    assert_eq!(said(cx), "2 blocks, put back");
    assert!(!editor.read_with(cx, |e, _| e.is_dragging_block()));
    assert_eq!(source(&editor, cx), src);
}

#[gpui::test]
fn right_puts_a_keyboard_picked_block_in_a_new_column_beside_the_one_above(
    cx: &mut TestAppContext,
) {
    let (editor, cx) = open(cx, "first\n\nsecond\n\nthird");
    select_top(&editor, cx, 2, 2);
    keys(cx, "space");
    draw(cx);
    keys(cx, "right");
    assert_eq!(
        said(cx),
        "Paragraph third, in a new column beside Paragraph second"
    );
    keys(cx, "left");
    assert_eq!(said(cx), "Paragraph third, below Paragraph second, 3 of 3");
    keys(cx, "right");
    keys(cx, "space");
    draw(cx);
    assert_eq!(
        said(cx),
        "Paragraph third, moved into a new column beside Paragraph second"
    );
    let out = source(&editor, cx);
    assert!(out.starts_with("first\n\n<!-- columns -->"), "{out}");
    assert!(out.contains("second") && out.contains("third"), "{out}");
}

#[gpui::test]
fn a_keyboard_picked_block_in_a_column_moves_out_of_the_columns(cx: &mut TestAppContext) {
    let (editor, cx) = open(
        cx,
        "top\n\n<!-- columns -->\n\n<!-- column 0.5 -->\n\nleft\n\n<!-- column 0.5 -->\n\nright\n\n<!-- /columns -->",
    );
    let right = editor.read_with(cx, |e, _| {
        let blocks = e.top_level_blocks();
        let cols = e.children_bounds(blocks[1].0);
        e.children_bounds(cols[1].0)[0].0
    });
    editor.update(cx, |e, _| {
        e.model
            .set_selection(BlockSelection::Blocks {
                anchor: right,
                head: right,
            })
            .unwrap()
    });
    draw(cx);
    keys(cx, "space");
    draw(cx);
    keys(cx, "up");
    assert_eq!(
        said(cx),
        "Paragraph right, out of the columns, below Paragraph top"
    );
    keys(cx, "space");
    draw(cx);
    assert_eq!(said(cx), "Paragraph right, moved below Paragraph top");
    assert_eq!(source(&editor, cx), "top\n\nright\n\nleft");
}

#[gpui::test]
fn a_label_is_the_kind_and_six_words(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "## Plans for the third quarter of the year\n\nnext");
    select_top(&editor, cx, 0, 0);
    keys(cx, "space");
    draw(cx);
    assert_eq!(
        said(cx),
        "Picked up Heading Plans for the third quarter of. Arrow keys move it, Space drops it, Escape cancels."
    );
    keys(cx, "escape");
}

#[gpui::test]
fn space_in_text_still_types_a_space(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "ab");
    let _ = &editor;
    keys(cx, "right space");
    assert!(!editor.read_with(cx, |e, _| e.is_dragging_block()));
    assert_eq!(source(&editor, cx), "a b");
}

#[gpui::test]
fn a_run_picked_up_by_the_keyboard_is_said_as_them(cx: &mut TestAppContext) {
    let (editor, cx) = open(cx, "a\n\nb\n\nc\n\nd");
    select_top(&editor, cx, 0, 2);
    keys(cx, "space");
    draw(cx);
    assert_eq!(
        said(cx),
        "Picked up 3 blocks. Arrow keys move them, Space drops them, Escape cancels."
    );
    keys(cx, "down");
    assert_eq!(said(cx), "3 blocks, below Paragraph d, 2 of 2");
    keys(cx, "space");
    draw(cx);
    assert_eq!(said(cx), "3 blocks, moved below Paragraph d");
    assert_eq!(source(&editor, cx), "d\n\na\n\nb\n\nc");
}
