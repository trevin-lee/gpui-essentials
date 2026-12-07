//! A flow under a finger, as on iPhone and iPad: raw touches go through GPUI's own gesture
//! recogniser, as the iOS platform's do.

mod common;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use common::*;
use gpui::{
    InteractiveElement as _, IntoElement as _, Modifiers, MouseButton, ParentElement as _, Pixels,
    Point, StatefulInteractiveElement as _, Styled as _, TestAppContext, TouchEvent, TouchId,
    TouchPhase, VisualTestContext, div, point,
};
use gpui_flow::*;

/// A flow in a window, as on iPad: with finger-sized targets, as iOS has from the start.
fn fingers(
    cx: &mut TestAppContext,
    build: impl FnOnce(Flow) -> Flow + 'static,
) -> (gpui::Entity<Flow>, Events, &mut VisualTestContext) {
    open(cx, move |f| {
        build(f).with_options(|o| o.touch_targets = true)
    })
}

/// One finger down at `from`, moved to `to` in a few steps, and lifted.
fn swipe(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    touch(cx, TouchPhase::Started, from);
    for i in 1..=4 {
        let t = i as f32 / 4.;
        touch(
            cx,
            TouchPhase::Moved,
            point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t),
        );
    }
    touch(cx, TouchPhase::Ended, to);
}

fn touch(cx: &mut VisualTestContext, phase: TouchPhase, at: Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: TouchId(1),
        phase,
        position: at,
        ..Default::default()
    });
    draw(cx);
}

fn tap(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
}

fn hold(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(600));
    draw(cx);
    touch(cx, TouchPhase::Ended, at);
}

fn menus(events: &Events) -> Vec<ContextTarget> {
    events
        .borrow()
        .iter()
        .filter_map(|e| match e {
            FlowEvent::ContextMenu { target, .. } => Some(target.clone()),
            _ => None,
        })
        .collect()
}

#[gpui::test]
fn a_finger_drags_a_node_and_pans_the_pane(cx: &mut TestAppContext) {
    let (flow, events, cx) = fingers(cx, with_three);
    let at = center(&flow, cx, "b");
    swipe(cx, at, offset(at, 60., 40.));
    flow.read_with(cx, |f, _| {
        assert_eq!(f.node("b").unwrap().position, xy(160., 290.));
        assert_eq!(f.selected_nodes(), ["b"]);
        assert_eq!(f.viewport(), Viewport::default());
    });
    assert!(
        events
            .borrow()
            .iter()
            .any(|e| matches!(e, FlowEvent::NodeDragStop(ids) if ids == &["b"]))
    );
    // The whole drag is one edit, sent when the finger lifts.
    let edits: Vec<_> = events
        .borrow()
        .iter()
        .filter_map(|e| match e {
            FlowEvent::Edits(ops) => Some(ops.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert!(matches!(&edits[0][..], [json::Op::PatchNode { id, .. }] if id == "b"));
    // On the empty pane, the flow follows the finger.
    let pane = screen(&flow, cx, xy(600., 60.));
    swipe(cx, pane, offset(pane, -50., 30.));
    flow.read_with(cx, |f, _| {
        let v = f.viewport();
        assert_eq!(v.zoom, 1.);
        assert!((v.x + 50.).abs() < 0.5 && (v.y - 30.).abs() < 0.5, "{v:?}");
        assert_eq!(f.node("b").unwrap().position, xy(160., 290.));
    });
}

#[gpui::test]
fn a_tap_selects_and_a_second_tap_is_a_double_tap(cx: &mut TestAppContext) {
    let (flow, events, cx) = fingers(cx, with_three);
    let at = center(&flow, cx, "c");
    // A finger that wobbles less than the slop still taps, and leaves the node where it was.
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Moved, offset(at, 3., 2.));
    touch(cx, TouchPhase::Ended, offset(at, 3., 2.));
    assert_eq!(flow.read_with(cx, |f, _| f.selected_nodes()), ["c"]);
    assert_eq!(position(&flow, cx, "c"), xy(400., 250.));
    tap(cx, at);
    let events = events.borrow();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, FlowEvent::NodeClick(id) if id == "c"))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, FlowEvent::NodeDoubleClick(id) if id == "c"))
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, FlowEvent::NodeDragStart(_)))
    );
}

#[gpui::test]
fn a_finger_connects_handles_and_resizes(cx: &mut TestAppContext) {
    let (flow, events, cx) = fingers(cx, |f| {
        with_three(f).with_node_kind("box", |_, ctx, _, _, _| {
            div()
                .size_full()
                .relative()
                .child(ctx.resizer(50., 50.))
                .into_any_element()
        })
    });
    let from = handle(&flow, cx, "a", HandleKind::Source);
    let to = handle(&flow, cx, "c", HandleKind::Target);
    swipe(cx, from, to);
    assert_eq!(flow.read_with(cx, |f, _| f.edges().len()), 2);
    assert!(
        events
            .borrow()
            .iter()
            .any(|e| matches!(e, FlowEvent::Connect(_)))
    );

    // A grip is a 44-point target: a finger 15 points off its corner still takes it.
    flow.update(cx, |f, cx| {
        f.add_node(
            Node::new("box", xy(100., 450.))
                .kind("box")
                .size(150., 100.),
            cx,
        );
        f.update_node("box", |n| n.selected = true, cx);
    });
    draw(cx);
    let grip = screen(&flow, cx, xy(265., 565.));
    swipe(cx, grip, offset(grip, 40., 20.));
    flow.read_with(cx, |f, _| {
        let n = f.node("box").unwrap();
        assert_eq!((n.width, n.height), (Some(190.), Some(120.)));
    });
}

#[gpui::test]
fn holding_still_asks_for_a_context_menu(cx: &mut TestAppContext) {
    let (flow, events, cx) = fingers(cx, with_three);
    let at = center(&flow, cx, "b");
    hold(cx, at);
    assert_eq!(menus(&events), [ContextTarget::Node("b".into())]);
    // It didn't move, and the lift isn't a click.
    assert_eq!(position(&flow, cx, "b"), xy(100., 250.));
    assert!(
        !events
            .borrow()
            .iter()
            .any(|e| matches!(e, FlowEvent::NodeClick(_)))
    );

    // On an edge, from a finger's distance (15 points off the line).
    let (s, t) = flow.read_with(cx, |f, _| {
        (
            f.handle_point("a", HandleKind::Source, None).unwrap(),
            f.handle_point("b", HandleKind::Target, None).unwrap(),
        )
    });
    hold(cx, offset(screen(&flow, cx, (s + t) * 0.5), 15., 0.));
    hold(cx, screen(&flow, cx, xy(600., 60.)));
    let menus = menus(&events);
    assert_eq!(menus[1], ContextTarget::Edge("a-b".into()));
    assert_eq!(menus[2], ContextTarget::Pane);
    let position = events.borrow().iter().rev().find_map(|e| match e {
        FlowEvent::ContextMenu { position, .. } => Some(*position),
        _ => None,
    });
    let p = position.unwrap();
    assert!((p.x - 600.).abs() < 0.5 && (p.y - 60.).abs() < 0.5, "{p:?}");
}

#[gpui::test]
fn a_right_click_asks_for_a_context_menu_too(cx: &mut TestAppContext) {
    let (flow, events, cx) = fingers(cx, with_three);
    cx.simulate_mouse_down(
        center(&flow, cx, "c"),
        MouseButton::Right,
        Modifiers::none(),
    );
    cx.simulate_mouse_up(
        center(&flow, cx, "c"),
        MouseButton::Right,
        Modifiers::none(),
    );
    let pane = screen(&flow, cx, xy(600., 60.));
    cx.simulate_mouse_down(pane, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(pane, MouseButton::Right, Modifiers::none());
    draw(cx);
    assert_eq!(
        menus(&events),
        [ContextTarget::Node("c".into()), ContextTarget::Pane]
    );
    assert!(flow.read_with(cx, |f, _| f.selected_nodes()).is_empty());
}

#[gpui::test]
fn a_finger_taps_a_nodrag_button_without_dragging_its_node(cx: &mut TestAppContext) {
    let clicks = Rc::new(Cell::new(0));
    let counted = clicks.clone();
    let (flow, _, cx) = fingers(cx, move |f| {
        with_three(f).with_node_kind("button", move |_, _, _, _, _| {
            let counted = counted.clone();
            div()
                .w(units(150.))
                .p(units(10.))
                .child(
                    div()
                        .id("go")
                        .h(units(30.))
                        .nodrag()
                        .on_click(move |_, _, _| counted.set(counted.get() + 1)),
                )
                .into_any_element()
        })
    });
    flow.update(cx, |f, cx| {
        f.update_node("b", |n| n.kind = "button".into(), cx);
    });
    draw(cx);
    draw(cx);
    let at = center(&flow, cx, "b");
    tap(cx, at);
    assert_eq!(clicks.get(), 1);
    flow.read_with(cx, |f, _| assert!(f.selected_nodes().is_empty()));
}

#[gpui::test]
fn navigating_a_finger_only_pans(cx: &mut TestAppContext) {
    let (flow, _, cx) = fingers(cx, with_three);
    flow.update(cx, |f, cx| f.set_pointer_mode(PointerMode::Navigate, cx));
    let at = center(&flow, cx, "b");
    swipe(cx, at, offset(at, 60., 40.));
    flow.read_with(cx, |f, _| {
        assert_eq!(f.node("b").unwrap().position, xy(100., 250.));
        let v = f.viewport();
        assert!((v.x - 60.).abs() < 0.5 && (v.y - 40.).abs() < 0.5, "{v:?}");
    });
}

#[gpui::test]
fn a_finger_takes_an_edge_from_further_than_the_mouse(cx: &mut TestAppContext) {
    let (flow, _, cx) = fingers(cx, with_three);
    let (s, t) = flow.read_with(cx, |f, _| {
        (
            f.handle_point("a", HandleKind::Source, None).unwrap(),
            f.handle_point("b", HandleKind::Target, None).unwrap(),
        )
    });
    let near = offset(screen(&flow, cx, (s + t) * 0.5), 18., 0.);
    // The mouse, 18 points off, misses it.
    cx.simulate_click(near, Modifiers::none());
    draw(cx);
    assert!(flow.read_with(cx, |f, _| f.selected_edges()).is_empty());
    tap(cx, near);
    assert_eq!(flow.read_with(cx, |f, _| f.selected_edges()), ["a-b"]);
}

#[gpui::test]
fn a_hosts_pinch_zooms_about_the_fingers(cx: &mut TestAppContext) {
    let (flow, _, cx) = fingers(cx, with_three);
    let at = screen(&flow, cx, xy(300., 200.));
    flow.update(cx, |f, cx| f.zoom_by(1.5, at, cx));
    flow.read_with(cx, |f, _| {
        assert_eq!(f.viewport().zoom, 1.5);
        let under = f.screen_to_flow(at);
        assert!((under.x - 300.).abs() < 0.01 && (under.y - 200.).abs() < 0.01);
    });
    // Or as GPUI's own pinch event, dispatched into the window.
    cx.simulate_event(gpui::PinchEvent {
        position: at,
        delta: -0.25,
        ..Default::default()
    });
    assert!((flow.read_with(cx, |f, _| f.viewport().zoom) - 1.125).abs() < 1e-5);
}

#[gpui::test]
fn on_the_mac_targets_come_with_the_first_finger(cx: &mut TestAppContext) {
    let (flow, _, cx) = open(cx, with_three);
    assert_eq!(
        flow.read_with(cx, |f, _| f.options.touch_targets),
        cfg!(target_os = "ios")
    );
    // The first finger is the pane's, and turns them on for the next.
    let pane = screen(&flow, cx, xy(600., 60.));
    swipe(cx, pane, offset(pane, -20., 0.));
    assert!(flow.read_with(cx, |f, _| f.options.touch_targets));
    let at = center(&flow, cx, "b");
    swipe(cx, at, offset(at, 60., 40.));
    assert_eq!(position(&flow, cx, "b"), xy(160., 290.));
}

fn ink_nodes(flow: &gpui::Entity<Flow>, cx: &VisualTestContext) -> Vec<Node> {
    flow.read_with(cx, |f, _| {
        f.nodes()
            .iter()
            .filter(|n| n.kind == "ink")
            .cloned()
            .collect()
    })
}

/// An iPad's canvas whose host says what each touch is made with (`kind`, which a test
/// changes as it goes), the Pencil pressing at half force, where only the Pencil inks.
fn pencil_and_fingers(
    cx: &mut TestAppContext,
    kind: Rc<Cell<PointerKind>>,
) -> (gpui::Entity<Flow>, Events, &mut VisualTestContext) {
    fingers(cx, move |f| {
        with_three(f)
            .with_pointer(move || match kind.get() {
                PointerKind::Pen => Pointer::new(PointerKind::Pen).with_force(0.5),
                other => Pointer::new(other),
            })
            .with_options(|o| o.finger_inks = false)
    })
}

#[gpui::test]
fn a_pencil_drag_draws_with_the_pen_and_never_pans(cx: &mut TestAppContext) {
    let kind = Rc::new(Cell::new(PointerKind::Pen));
    let (flow, _, cx) = pencil_and_fingers(cx, kind);
    let brush = Pen::new(ink::InkTool::Brush, 0x2030_d0ff, 4.);
    flow.update(cx, |f, cx| f.set_tool(Tool::Pen(brush), cx));
    let from = screen(&flow, cx, xy(600., 60.));
    swipe(cx, from, offset(from, 120., 40.));
    let ink = ink_nodes(&flow, cx);
    assert_eq!(ink.len(), 1, "the Pencil's drag is a stroke");
    assert_eq!(flow.read_with(cx, |f, _| f.viewport()), Viewport::default());
    let stroke = ink::InkStroke::of(&ink[0]).unwrap();
    assert_eq!(stroke.tool, ink::InkTool::Brush);
    let (first, last) = (stroke.points[0], *stroke.points.last().unwrap());
    let (a, b) = (stroke.place(first.x, first.y), stroke.place(last.x, last.y));
    assert!(
        (a.x - 600.).abs() < 0.5 && (b.x - 720.).abs() < 0.5,
        "{a:?} {b:?}"
    );
    assert!(
        stroke.points.iter().all(|p| p.force == 0.5),
        "pressed as hard as the host says"
    );
    // Starting on a node, it draws over it and leaves it where it was.
    let on = center(&flow, cx, "b");
    swipe(cx, on, offset(on, 60., 40.));
    assert_eq!(ink_nodes(&flow, cx).len(), 2);
    assert_eq!(position(&flow, cx, "b"), xy(100., 250.));
    assert_eq!(flow.read_with(cx, |f, _| f.viewport()), Viewport::default());
    // A tap is a dot.
    tap(cx, screen(&flow, cx, xy(650., 450.)));
    assert_eq!(ink_nodes(&flow, cx).len(), 3);
}

#[gpui::test]
fn a_pencil_drag_rubs_out_with_the_eraser(cx: &mut TestAppContext) {
    let kind = Rc::new(Cell::new(PointerKind::Pen));
    let (flow, _, cx) = pencil_and_fingers(cx, kind);
    flow.update(cx, |f, cx| {
        f.set_tool(Tool::Pen(Pen::new(ink::InkTool::Ball, 0xff, 3.)), cx)
    });
    let from = screen(&flow, cx, xy(600., 60.));
    swipe(cx, from, offset(from, 120., 0.));
    assert_eq!(ink_nodes(&flow, cx).len(), 1);
    flow.update(cx, |f, cx| f.set_tool(Tool::Eraser, cx));
    let across = screen(&flow, cx, xy(660., 20.));
    swipe(cx, across, offset(across, 0., 80.));
    assert!(ink_nodes(&flow, cx).is_empty());
    assert_eq!(flow.read_with(cx, |f, _| f.viewport()), Viewport::default());
}

#[gpui::test]
fn a_finger_drag_pans_and_a_tap_selects_whatever_the_tool(cx: &mut TestAppContext) {
    let kind = Rc::new(Cell::new(PointerKind::Finger));
    let (flow, _, cx) = pencil_and_fingers(cx, kind.clone());
    for tool in [
        Tool::Pen(Pen::new(ink::InkTool::Ball, 0xff, 3.)),
        Tool::Eraser,
    ] {
        flow.update(cx, |f, cx| {
            f.set_tool(tool, cx);
            f.set_viewport(Viewport::default(), cx);
        });
        let pane = screen(&flow, cx, xy(600., 60.));
        swipe(cx, pane, offset(pane, -50., 30.));
        flow.read_with(cx, |f, _| {
            let v = f.viewport();
            assert!(
                (v.x + 50.).abs() < 0.5 && (v.y - 30.).abs() < 0.5,
                "{tool:?}: {v:?}"
            );
        });
        // A tap on a node selects it, and one on the pane puts no dot down.
        tap(cx, center(&flow, cx, "c"));
        assert_eq!(flow.read_with(cx, |f, _| f.selected_nodes()), ["c"]);
        tap(cx, screen(&flow, cx, xy(650., 450.)));
        assert!(ink_nodes(&flow, cx).is_empty(), "{tool:?}");
    }
    // The Pencil, just after, still draws.
    flow.update(cx, |f, cx| {
        f.set_tool(Tool::Pen(Pen::new(ink::InkTool::Ball, 0xff, 3.)), cx)
    });
    kind.set(PointerKind::Pen);
    let from = screen(&flow, cx, xy(600., 60.));
    swipe(cx, from, offset(from, 80., 20.));
    assert_eq!(ink_nodes(&flow, cx).len(), 1);
}

#[gpui::test]
fn where_no_one_says_what_touches_a_finger_draws_with_the_pen(cx: &mut TestAppContext) {
    // A phone's canvas: no stylus to tell apart, and fingers ink (the default).
    let (flow, _, cx) = fingers(cx, with_three);
    flow.update(cx, |f, cx| {
        f.set_tool(Tool::Pen(Pen::new(ink::InkTool::Ball, 0xff, 3.)), cx)
    });
    let from = screen(&flow, cx, xy(600., 60.));
    swipe(cx, from, offset(from, 100., 30.));
    assert_eq!(ink_nodes(&flow, cx).len(), 1);
    assert_eq!(flow.read_with(cx, |f, _| f.viewport()), Viewport::default());
    // And with the select tool it pans, as ever (off the stroke, which it would move).
    flow.update(cx, |f, cx| f.set_tool(Tool::Select, cx));
    let pane = screen(&flow, cx, xy(650., 450.));
    swipe(cx, pane, offset(pane, -40., 0.));
    assert!((flow.read_with(cx, |f, _| f.viewport().x) + 40.).abs() < 0.5);
}
