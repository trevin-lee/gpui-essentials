//! TextView: it lays Markdown out to its width, selects and copies, hands link presses to the
//! host, and asks for no frames while idle. Laid out with Core Text, as on screen.

#![cfg(target_os = "macos")]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AppContext as _, Context, InteractiveElement as _, IntoElement, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Render, Styled as _,
    TestAppContext, TestDispatcher, VisualTestContext, Window, div, point, px,
};
use gpui_core::{Root, TextView};

const DOC: &str = "# A heading\n\nA paragraph with [a link](https://example.test/x) and **bold** text that goes on long enough to wrap when the view is narrow.\n\n- one\n- two\n\n```\ncode here\n```";

struct Doc {
    width: f32,
    links: Rc<RefCell<Vec<String>>>,
}

impl Render for Doc {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let links = self.links.clone();
        div().p(px(10.)).child(
            div()
                .w(px(self.width))
                .debug_selector(|| "doc".into())
                .child(
                    TextView::markdown("doc", DOC)
                        .selectable(true)
                        .on_link_click(move |url, _, _, _| {
                            links.borrow_mut().push(url.to_string())
                        }),
                ),
        )
    }
}

fn open(cx: &mut TestAppContext, width: f32) -> (Rc<RefCell<Vec<String>>>, &mut VisualTestContext) {
    cx.update(gpui_core::init);
    let links = Rc::new(RefCell::new(Vec::new()));
    let l = links.clone();
    let (_, vcx) = cx.add_window_view(move |window, cx| {
        let doc = cx.new(|_| Doc { width, links: l });
        Root::new(doc, window, cx)
    });
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
    (links, vcx)
}

fn app() -> TestAppContext {
    TestAppContext::build_with_text_system(
        TestDispatcher::new(0),
        None,
        Arc::new(gpui_platform_apple::AppleTextSystem::new()),
    )
}

#[test]
fn a_narrower_view_is_taller() {
    let mut cx = app();
    let (_, vcx) = open(&mut cx, 600.);
    let wide = vcx.debug_bounds("doc").unwrap().size.height;
    let mut cx = app();
    let (_, vcx) = open(&mut cx, 160.);
    let narrow = vcx.debug_bounds("doc").unwrap().size.height;
    assert!(narrow > wide, "{narrow:?} at 160 wide, {wide:?} at 600");
}

#[test]
fn select_all_copies_the_text() {
    let mut cx = app();
    let (_, vcx) = open(&mut cx, 600.);
    let b = vcx.debug_bounds("doc").unwrap();
    // A click in the view gives it the focus (and starts a selection there).
    vcx.simulate_click(
        point(b.left() + px(4.), b.top() + px(4.)),
        Modifiers::none(),
    );
    vcx.simulate_keystrokes("cmd-a cmd-c");
    let copied = vcx
        .update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()))
        .unwrap();
    assert!(
        copied.starts_with("A heading\n\nA paragraph with a link and bold text"),
        "{copied:?}"
    );
    assert!(copied.contains("one\ntwo"), "{copied:?}");
    assert!(copied.ends_with("code here"), "{copied:?}");
    assert!(
        !copied.contains("https://"),
        "the link's address isn't its text"
    );
}

#[test]
fn a_drag_selects_and_a_press_on_a_link_is_the_hosts() {
    let mut cx = app();
    let (links, vcx) = open(&mut cx, 600.);
    let b = vcx.debug_bounds("doc").unwrap();
    // Drag across the heading: a selection, and no link.
    let (from, to) = (
        point(b.left() + px(2.), b.top() + px(10.)),
        point(b.left() + px(80.), b.top() + px(10.)),
    );
    vcx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: from,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    vcx.simulate_event(MouseMoveEvent {
        position: to,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::none(),
    });
    vcx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: to,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    vcx.simulate_keystrokes("cmd-c");
    let copied = vcx
        .update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()))
        .unwrap_or_default();
    assert!(
        !copied.is_empty() && "A heading".starts_with(&copied),
        "{copied:?}"
    );
    assert!(links.borrow().is_empty());
    // Find the link by pressing along the paragraph's first row until the host hears of it.
    let mut x = b.left() + px(2.);
    while links.borrow().is_empty() && x < b.right() {
        for y in [px(40.), px(48.), px(56.)] {
            let at = point(x, b.top() + y);
            vcx.simulate_click(at, Modifiers::none());
            if !links.borrow().is_empty() {
                break;
            }
        }
        x += px(8.);
    }
    assert_eq!(
        links.borrow().first().map(String::as_str),
        Some("https://example.test/x")
    );
}

#[test]
fn a_view_asks_for_no_frames_while_idle() {
    let mut cx = app();
    let (_, vcx) = open(&mut cx, 400.);
    for _ in 0..30 {
        vcx.executor().advance_clock(Duration::from_millis(16));
        assert_eq!(vcx.update(|window, cx| window.simulate_next_frame(cx)), 0);
        vcx.run_until_parked();
    }
}

#[test]
fn right_to_left_text_wraps_like_any_other() {
    // Arabic runs leftwards in a shaped line; it still wraps to the view's width.
    struct Rtl;
    impl Render for Rtl {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(120.)).debug_selector(|| "rtl".into()).child(TextView::markdown(
                "rtl",
                "يرجى إرسال خطة الدراسة المحدثة قبل التسجيل يرجى إرسال خطة الدراسة المحدثة قبل التسجيل",
            ))
        }
    }
    let mut cx = app();
    cx.update(gpui_core::init);
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let v = cx.new(|_| Rtl);
        Root::new(v, window, cx)
    });
    vcx.run_until_parked();
    let one_row = px(30.);
    assert!(
        vcx.debug_bounds("rtl").unwrap().size.height > one_row * 3.,
        "it didn't wrap"
    );
}

#[test]
fn it_draws_in_the_colour_of_the_text_around_it() {
    // The dark theme's text is light: no glyph of the view may be dark (as it was when its
    // style was read where GPUI doesn't apply its parents').
    let mut cx = app();
    let (_, vcx) = open(&mut cx, 600.);
    let b = vcx.debug_bounds("doc").unwrap();
    let dark = vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let s = window.scale_factor();
        let scene = window.rendered_scene();
        scene
            .monochrome_sprites
            .iter()
            .map(|g| (&g.bounds, g.color))
            .chain(scene.subpixel_sprites.iter().map(|g| (&g.bounds, g.color)))
            .filter(|(g, _)| {
                b.contains(&gpui::point(
                    px(g.origin.x.as_f32() / s),
                    px(g.origin.y.as_f32() / s),
                ))
            })
            .filter(|(_, c)| c.l < 0.5)
            .count()
    });
    assert_eq!(dark, 0, "glyphs drawn dark on the dark theme");
}

#[test]
fn a_hosts_style_reaches_what_is_drawn() {
    use gpui::Hsla;
    use gpui_core::text::{InlineCodeStyle, TextViewColors};
    const RED: Hsla = Hsla {
        h: 0.,
        s: 0.9,
        l: 0.5,
        a: 1.,
    };
    const BLUE: Hsla = Hsla {
        h: 0.6,
        s: 0.9,
        l: 0.5,
        a: 1.,
    };
    const GREEN: Hsla = Hsla {
        h: 0.33,
        s: 0.9,
        l: 0.4,
        a: 1.,
    };
    struct Styled(gpui_core::TextViewStyle, &'static str);
    impl Render for Styled {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(400.))
                .debug_selector(|| "styled".into())
                .child(TextView::markdown("s", self.1).style(self.0.clone()))
        }
    }
    let style = gpui_core::TextViewStyle {
        inline_code: InlineCodeStyle {
            background: Some(BLUE),
            color: Some(GREEN),
            padding: Some(px(4.)),
            radius: Some(px(3.)),
            ..Default::default()
        },
        colors: TextViewColors {
            list_marker: Some(RED),
            rule: Some(RED),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut cx = app();
    cx.update(gpui_core::init);
    let st = style.clone();
    let (_, vcx) = cx.add_window_view(move |window, cx| {
        let v = cx.new(|_| Styled(st, "Some `code` here\n\n- item\n\n---"));
        Root::new(v, window, cx)
    });
    vcx.run_until_parked();
    let (glyphs, fills) = vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let scene = window.rendered_scene();
        let glyphs: Vec<Hsla> = scene
            .monochrome_sprites
            .iter()
            .map(|g| g.color)
            .chain(scene.subpixel_sprites.iter().map(|g| g.color))
            .collect();
        let fills: Vec<Hsla> = scene
            .quads
            .iter()
            .filter_map(|q| q.background.as_solid())
            .collect();
        (glyphs, fills)
    });
    let near = |a: Hsla, b: Hsla| (a.h - b.h).abs() < 0.02 && (a.l - b.l).abs() < 0.05;
    assert!(fills.iter().any(|c| near(*c, BLUE)), "inline code's fill");
    assert!(
        glyphs.iter().any(|c| near(*c, GREEN)),
        "inline code's text colour"
    );
    assert!(
        glyphs.iter().any(|c| near(*c, RED)),
        "the list marker's colour"
    );
    assert!(fills.iter().any(|c| near(*c, RED)), "the rule's colour");

    // Tighter heading margins make a shorter view.
    let height = |top: Option<gpui::Pixels>, bottom: Option<gpui::Pixels>| {
        let mut cx = app();
        cx.update(gpui_core::init);
        let s = gpui_core::TextViewStyle {
            heading_margin_top: top,
            heading_margin_bottom: bottom,
            ..Default::default()
        };
        let (_, vcx) = cx.add_window_view(move |window, cx| {
            let v = cx.new(|_| Styled(s, "Intro\n\n# Heading\n\nText"));
            Root::new(v, window, cx)
        });
        vcx.run_until_parked();
        vcx.debug_bounds("styled").unwrap().size.height
    };
    assert!(height(Some(px(2.)), Some(px(2.))) < height(None, None));
}

#[test]
fn copying_works_with_no_init_and_no_root() {
    // A host that embeds a TextView and never calls gpui_core::init.
    struct Bare;
    impl Render for Bare {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(300.))
                .debug_selector(|| "bare".into())
                .child(TextView::markdown("bare", "Copy me").selectable(true))
        }
    }
    let mut cx = app();
    let (_, vcx) = cx.add_window_view(|_, _| Bare);
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
    let b = vcx.debug_bounds("bare").unwrap();
    vcx.simulate_click(
        gpui::point(b.left() + px(4.), b.top() + px(4.)),
        Modifiers::none(),
    );
    vcx.simulate_keystrokes("cmd-a cmd-c");
    let copied = vcx.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()));
    assert_eq!(copied.as_deref(), Some("Copy me"));
}

/// A reply with a phone link the host has a menu for, a web link it doesn't, and plain words,
/// inside a row with a right-click menu of its own.
struct Menus {
    menus: Rc<RefCell<Vec<String>>>,
    clicks: Rc<RefCell<Vec<String>>>,
    row: Rc<RefCell<usize>>,
}

impl Render for Menus {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (menus, clicks, row) = (self.menus.clone(), self.clicks.clone(), self.row.clone());
        div()
            .id("row")
            .p(px(10.))
            .w(px(600.))
            .on_mouse_down(MouseButton::Right, move |_, _, _| *row.borrow_mut() += 1)
            .child(
                div().debug_selector(|| "menus".into()).child(
                    TextView::markdown(
                        "menus",
                        "[555 0100 call](tel:5550100) [the website](https://example.test)\n\nNo links here at all.",
                    )
                    .selectable(true)
                    .on_link_click(move |url, _, _, _| clicks.borrow_mut().push(url.to_string()))
                    .on_link_menu(move |url, _, _, _| {
                        menus.borrow_mut().push(url.to_string());
                        url.starts_with("tel:")
                    }),
                ),
            )
    }
}

#[test]
fn a_right_click_or_a_long_press_on_a_link_is_the_hosts_menu() {
    use gpui::{TouchEvent, TouchId, TouchPhase};
    let mut cx = app();
    cx.update(gpui_core::init);
    let (menus, clicks, row) = (
        Rc::<RefCell<Vec<String>>>::default(),
        Rc::<RefCell<Vec<String>>>::default(),
        Rc::new(RefCell::new(0)),
    );
    let (m, c, r) = (menus.clone(), clicks.clone(), row.clone());
    let (_, vcx) = cx.add_window_view(move |window, cx| {
        let v = cx.new(|_| Menus {
            menus: m,
            clicks: c,
            row: r,
        });
        Root::new(v, window, cx)
    });
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
    let b = vcx.debug_bounds("menus").unwrap();
    let first = point(b.left() + px(10.), b.top() + px(8.));
    let right_click = |vcx: &mut VisualTestContext, at| {
        vcx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
        vcx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
        vcx.run_until_parked();
    };
    // On the phone link: the host's menu, which takes it, so the row's doesn't open.
    right_click(vcx, first);
    assert_eq!(*menus.borrow(), ["tel:5550100"]);
    assert_eq!(*row.borrow(), 0);
    // Off any link: the row's.
    right_click(vcx, point(b.left() + px(10.), b.bottom() - px(6.)));
    assert_eq!(menus.borrow().len(), 1);
    assert_eq!(*row.borrow(), 1);
    // On the web link, which the host leaves be: asked, then the row's.
    let mut x = b.left() + px(120.);
    while menus.borrow().len() < 2 && x < b.right() {
        right_click(vcx, point(x, first.y));
        x += px(8.);
    }
    assert_eq!(
        menus.borrow().last().map(String::as_str),
        Some("https://example.test")
    );
    assert!(*row.borrow() >= 2);
    assert!(clicks.borrow().is_empty(), "a right-click isn't a press");
    // A finger held on the phone link: the menu, and letting go isn't a tap on it.
    let touch = |vcx: &mut VisualTestContext, phase| {
        vcx.simulate_event(TouchEvent {
            id: TouchId(1),
            phase,
            position: first,
            predicted_position: None,
            force: None,
        });
        vcx.run_until_parked();
    };
    // A short touch on it is a tap: the link's press.
    touch(vcx, TouchPhase::Started);
    touch(vcx, TouchPhase::Ended);
    vcx.executor().advance_clock(Duration::from_millis(800));
    vcx.run_until_parked();
    assert_eq!(*clicks.borrow(), ["tel:5550100"]);
    clicks.borrow_mut().clear();
    let n = menus.borrow().len();
    touch(vcx, TouchPhase::Started);
    vcx.executor().advance_clock(Duration::from_millis(800));
    vcx.run_until_parked();
    assert_eq!(menus.borrow().len(), n + 1);
    assert_eq!(
        menus.borrow().last().map(String::as_str),
        Some("tel:5550100")
    );
    touch(vcx, TouchPhase::Ended);
    assert!(clicks.borrow().is_empty(), "{:?}", clicks.borrow());
}
