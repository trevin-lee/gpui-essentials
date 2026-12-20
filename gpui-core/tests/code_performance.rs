//! A code editor on a long file, timed: a character typed and the frame after it, and a frame
//! scrolled, on a 5,000-line Rust file laid out with Core Text (and coloured, with the
//! `highlight` feature). Run it in release for the numbers that matter:
//! `cargo test -p gpui-core --release --features highlight --test code_performance -- --nocapture`.
//! In a debug build it only checks nothing takes absurdly long.

#![cfg(target_os = "macos")]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, ScrollDelta,
    ScrollEvent, Styled as _, TestAppContext, TestDispatcher, VisualTestContext, Window, div,
    point, px,
};
use gpui_core::{Input, InputState, Root};

struct Editor {
    code: Entity<InputState>,
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div()
                .w(px(900.))
                .h(px(700.))
                .child(Input::new(&self.code).size_full()),
        )
    }
}

/// A Rust file of about `lines` lines.
fn rust_file(lines: usize) -> String {
    let mut out = String::from("use std::collections::HashMap;\n\n");
    let mut i = 0;
    while out.lines().count() < lines {
        out.push_str(&format!(
            "/// Adds the {i}th pair of numbers, and says so.\npub fn add_{i}(a: u64, b: u64) -> u64 {{\n    let total = a + b; // the sum\n    if total > {i} {{\n        println!(\"big: {{}}\", total);\n    }}\n    let mut map: HashMap<&str, u64> = HashMap::new();\n    map.insert(\"total\", total);\n    total\n}}\n\n"
        ));
        i += 1;
    }
    out
}

fn open(cx: &mut TestAppContext, text: String) -> (Entity<InputState>, &mut VisualTestContext) {
    cx.update(gpui_core::init);
    let made = Rc::new(RefCell::new(None));
    let m = made.clone();
    let (_, vcx) = cx.add_window_view(move |window, cx| {
        let code = cx.new(|cx| {
            let s = InputState::code(window, cx).default_value(text);
            #[cfg(feature = "highlight")]
            let s = s.highlight(
                gpui_core::highlight::Highlighter::new().into_fn(
                    gpui_core::highlight::SyntaxTheme::from_theme(&gpui_core::Theme::default()),
                ),
                "rust",
            );
            s
        });
        *m.borrow_mut() = Some(code.clone());
        let editor = cx.new(|_| Editor { code });
        Root::new(editor, window, cx)
    });
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
    let code = made.borrow().clone().unwrap();
    vcx.update(|window, cx| code.update(cx, |f, cx| f.focus(window, cx)));
    vcx.run_until_parked();
    (code, vcx)
}

/// One frame: laid out, prepainted and painted.
fn frame(vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

#[test]
fn a_long_rust_file_types_and_scrolls_within_a_frame() {
    let mut cx = TestAppContext::build_with_text_system(
        TestDispatcher::new(0),
        None,
        Arc::new(gpui_platform_apple::AppleTextSystem::new()),
    );
    let text = rust_file(5_000);
    let lines = text.lines().count();
    let (code, vcx) = open(&mut cx, text);
    frame(vcx);
    // Into the middle of the file.
    let middle = code.read_with(vcx, |c, _| {
        let v = c.value();
        v.match_indices('\n').nth(2_500).map_or(0, |(i, _)| i)
    });
    code.update(vcx, |c, cx| c.select(middle..middle, cx));
    frame(vcx);
    vcx.run_until_parked();

    // A character typed, and the frame that shows it (what the UI thread does; colouring
    // again, where it's done away from it, is timed apart below).
    // Typed straight into the field (as the input method does), so the test's dispatcher
    // doesn't run the colouring on this thread meanwhile: it's timed on its own below.
    let mut typing = Vec::new();
    for _ in 0..20 {
        let start = Instant::now();
        vcx.update(|window, cx| {
            code.update(cx, |c, cx| {
                gpui::EntityInputHandler::replace_text_in_range(c, None, "x", window, cx)
            })
        });
        frame(vcx);
        typing.push(start.elapsed());
    }
    let start = Instant::now();
    vcx.run_until_parked();
    let settle = start.elapsed();

    // A frame scrolled by the wheel.
    // The editor's middle (debug selectors aren't there in release builds).
    let middle_of_editor = point(px(450.), px(350.));
    let mut scrolling = Vec::new();
    for i in 0..20 {
        let dy = if i % 2 == 0 { -240. } else { 120. };
        let start = Instant::now();
        vcx.simulate_event(ScrollEvent {
            position: middle_of_editor,
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            ..Default::default()
        });
        frame(vcx);
        scrolling.push(start.elapsed());
    }
    let (t, s) = (median(typing), median(scrolling));
    // The colouring of the whole file, once: what the background does after an edit.
    #[cfg(feature = "highlight")]
    let colouring = {
        let f = gpui_core::highlight::Highlighter::new().into_fn(
            gpui_core::highlight::SyntaxTheme::from_theme(&gpui_core::Theme::default()),
        );
        let text = code.read_with(vcx, |c, _| c.value().to_string());
        let start = Instant::now();
        let _ = f("rust", &text);
        start.elapsed()
    };
    #[cfg(not(feature = "highlight"))]
    let colouring = Duration::ZERO;
    eprintln!(
        "{lines} lines: a character typed and drawn {t:?}, a frame scrolled {s:?}, the whole file coloured {colouring:?} (settled after typing in {settle:?})"
    );
    // Generous, for a debug build on a busy runner.
    assert!(t < Duration::from_secs(2), "{t:?} a keystroke");
    assert!(s < Duration::from_secs(2), "{s:?} a scroll");
}
