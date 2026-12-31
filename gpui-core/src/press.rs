//! Something to press, with no look of its own: the host styles it. It takes the focus with
//! Tab, shows the theme's focus ring when the keyboard put the focus there, presses with a
//! click, a tap, Enter or Space, and tells assistive technology what it is.
//!
//! A click counts for what the pointer went down on, also when the view is drawn again before
//! the release and it has moved from under the pointer (something above it loaded and grew).
//! GPUI's own click needs the pointer over the element at both ends, so it would be lost.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, BoxShadow, ClickEvent, DispatchPhase, Div, Element, ElementId,
    FocusHandle, GlobalElementId, Hsla, InspectorElementId, InteractiveElement, Interactivity,
    IntoElement, LayoutId, MouseButton, MouseClickEvent, MouseDownEvent, MouseUpEvent,
    ParentElement, Pixels, RenderOnce, Role, SharedString, Stateful, StatefulInteractiveElement,
    StyleRefinement, Styled, Toggled, Window, accesskit, div, point, prelude::FluentBuilder as _,
    px, relative,
};

use crate::size::{Disableable, Selectable};
use crate::theme::ActiveTheme as _;

type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// How far the pointer may be at the release from where it went down and still be in the same
/// spot, for a control that moved: a hand's tremble. Further, and the press was let go of.
const SAME_SPOT: f64 = 4.;

/// A press on a control, from the pointer going down on it to the release: where it went down,
/// and what the control did in the frame it was pressed in. A control is known by its id from
/// frame to frame, and a list's third row may be another item by the release.
struct Held {
    down: MouseDownEvent,
    action: OnClick,
}

type Holding = Rc<RefCell<Option<Held>>>;

/// A control that's still clicked if it moved during the press. Drawn unchanged; it adds only
/// what GPUI's click doesn't: a release where the pointer went down, with the control no longer
/// there. Everything else is GPUI's.
struct Clicked<E> {
    inner: E,
    /// The press on it, which its mouse-down listener puts here. None while it can't be pressed.
    holding: Option<Holding>,
}

impl<E> Clicked<E> {
    /// Takes over the last frame's press. One frame disabled, or not drawn, and it's forgotten:
    /// GPUI keeps an element's state only while each frame asks for it.
    fn carry_over(holding: &Holding, id: &GlobalElementId, window: &mut Window) {
        window.with_element_state(id, |last: Option<Holding>, _| {
            if let Some(last) = last {
                holding.replace(last.take());
            }
            ((), holding.clone())
        });
    }

    fn listen(holding: &Holding, bounds: Bounds<Pixels>, window: &mut Window) {
        window.on_mouse_event({
            let holding = holding.clone();
            // A new press, wherever it is, ends the last. If it's on this, its own mouse-down
            // listener keeps it, in the bubble phase.
            move |_: &MouseDownEvent, phase, _, _| {
                if phase == DispatchPhase::Capture {
                    holding.take();
                }
            }
        });
        let holding = holding.clone();
        let mut moved = None;
        window.on_mouse_event(move |up: &MouseUpEvent, phase, window, cx| match phase {
            DispatchPhase::Capture => {
                moved = holding.take().filter(|held| {
                    up.button == held.down.button
                        && (up.position - held.down.position).magnitude() <= SAME_SPOT
                        && !bounds.contains(&up.position)
                        && !cx.has_active_drag()
                });
            }
            // As GPUI's click is, and before a click on what this is in: the listeners of what's
            // painted later run first.
            DispatchPhase::Bubble => {
                if let Some(held) = moved.take() {
                    cx.stop_propagation();
                    let click = ClickEvent::Mouse(MouseClickEvent {
                        down: held.down,
                        up: up.clone(),
                    });
                    (held.action)(&click, window, cx);
                }
            }
        });
    }
}

impl<E: Element> Element for Clicked<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.inner.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.inner.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.inner.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.inner
            .prepaint(id, inspector, bounds, layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let (Some(holding), Some(id)) = (&self.holding, id) {
            Self::carry_over(holding, id, window);
            Self::listen(holding, bounds, window);
        }
        self.inner
            .paint(id, inspector, bounds, layout, prepaint, window, cx)
    }

    fn a11y_role(&self) -> Option<accesskit::Role> {
        self.inner.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        self.inner.write_a11y_info(node);
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut gpui::A11ySubtreeBuilder,
    ) {
        self.inner.a11y_synthetic_children(prepaint, builder);
    }
}

/// The focus ring the theme draws around something focused from the keyboard: the ring colour
/// at 60% (3:1 against the page in both themes; the web's `ring-ring/50` isn't in the dark),
/// three pixels wide outside the element, as the web's `ring-3`, so nothing moves when it shows.
pub fn focus_ring(cx: &App) -> BoxShadow {
    BoxShadow {
        color: cx.theme().focus_ring(),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(3.),
        inset: false,
    }
}

/// A ring just outside its parent's edge, drawn as an element of its own: `ring`'s colour, as
/// wide as its spread, round a parent whose corners are `radius` and whose border is `border`
/// wide (a child is placed from inside the border). Add it as the parent's child while the
/// ring shows (the parent is then `relative`, and doesn't clip its children).
///
/// GPUI draws an outer shadow under its element as well as round it, so a ring drawn as the
/// element's own shadow shows through a see-through fill (an outline or ghost button turns
/// grey). This is an inset shadow on a box that much bigger than the parent all round: a ring
/// outside the parent, with nothing of it under the parent.
pub fn ring_outside(ring: BoxShadow, radius: Pixels, border: Pixels) -> Div {
    let w = ring.spread_radius;
    let out = -(w + border);
    div()
        .absolute()
        .top(out)
        .left(out)
        .right(out)
        .bottom(out)
        .rounded(radius + w)
        .shadow(vec![BoxShadow {
            inset: true,
            offset: point(px(0.), px(0.)),
            ..ring
        }])
}

/// `ring` drawn inside its element's edge instead of outside: for a container that clips what's
/// in it (a scroll area, a table's body), where a ring outside would be cut off. An inset
/// shadow is never drawn under the element.
pub fn ring_inside(ring: BoxShadow) -> BoxShadow {
    BoxShadow {
        inset: true,
        offset: point(px(0.), px(0.)),
        ..ring
    }
}

/// Whether `focus` has the focus and the keyboard put it there (the web's `:focus-visible`).
/// GPUI draws the window again when either changes, so what's drawn from this stays right.
pub fn focus_visible(focus: &FocusHandle, window: &Window) -> bool {
    focus.is_focused(window) && window.last_input_was_keyboard()
}

/// Makes `el` the containing block for an absolutely placed child (a [`ring_outside`]), unless
/// it already is one.
pub(crate) fn hold_ring<E: Styled>(mut el: E) -> E {
    if el.style().position.is_none() {
        el = el.relative();
    }
    el
}

/// Something to press. Style it like a `div` (it is one), give it children, and handle
/// [`on_click`](Press::on_click). When [`disabled`](Disableable::disabled) it takes no focus
/// and ignores presses; how it looks then is the host's to say.
#[derive(IntoElement)]
pub struct Press {
    id: ElementId,
    base: Stateful<Div>,
    role: Role,
    label: Option<SharedString>,
    disabled: bool,
    selected: Option<bool>,
    on_click: Option<OnClick>,
    focus: Option<FocusHandle>,
    tab_stop: bool,
    ring: bool,
    ring_color: Option<Hsla>,
    min_hit: Option<Pixels>,
    focus_on_press: bool,
}

impl Press {
    pub fn new(id: impl Into<ElementId>) -> Self {
        let id = id.into();
        Self {
            base: div().id(id.clone()),
            id,
            role: Role::Button,
            label: None,
            disabled: false,
            selected: None,
            on_click: None,
            focus: None,
            tab_stop: true,
            ring: true,
            ring_color: None,
            min_hit: None,
            focus_on_press: true,
        }
    }

    /// What it is to assistive technology: a button unless told otherwise (a check box, a
    /// radio button, a tab, a link…).
    pub fn role(mut self, role: Role) -> Self {
        self.role = role;
        self
    }

    /// What it's called to assistive technology, when its children don't say (an icon).
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Called on a click, a tap, or Enter or Space while it has the focus.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }

    /// Uses this focus handle instead of its own, so the host can focus it.
    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    /// Whether Tab stops on it (it does unless told not to).
    pub fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab_stop = tab_stop;
        self
    }

    /// Whether it draws the theme's focus ring (it does unless told not to, for a host that
    /// draws its own).
    pub fn focus_ring(mut self, ring: bool) -> Self {
        self.ring = ring;
        self
    }

    /// Takes presses in an area at least `side` each way, centred on it, without changing its
    /// layout: a finger's 44 points around a small control. Each axis grows only if it's
    /// shorter than `side`, across the whole control: a 138 by 40 button takes presses 138 by
    /// 44. Where the area reaches past it, it's laid over what's around it, so don't use it on
    /// controls stacked flush against each other (a list of options): it would take their
    /// neighbours' presses.
    pub fn min_hit(mut self, side: Pixels) -> Self {
        self.min_hit = Some(side);
        self
    }

    /// Whether a pointer press gives it the focus (it does unless told not to). A grid or a
    /// toolbar that keeps the focus itself says no; Tab and the keyboard still reach it.
    pub fn focus_on_press(mut self, focus: bool) -> Self {
        self.focus_on_press = focus;
        self
    }

    /// Draws the focus ring in this colour instead of the theme's (for a host with a palette of
    /// its own). It's drawn as given: pass it at the strength it should show.
    pub fn focus_ring_color(mut self, color: impl Into<Hsla>) -> Self {
        self.ring_color = Some(color.into());
        self
    }
}

impl Disableable for Press {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Selectable for Press {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    fn is_selected(&self) -> bool {
        self.selected.unwrap_or(false)
    }
}

impl Styled for Press {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl ParentElement for Press {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.base.extend(elements)
    }
}

impl InteractiveElement for Press {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for Press {}

impl RenderOnce for Press {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = self.focus.clone().unwrap_or_else(|| {
            window
                .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        });
        let ring = match self.ring_color {
            Some(color) => BoxShadow {
                color,
                ..focus_ring(cx)
            },
            None => focus_ring(cx),
        };
        let toggles = matches!(
            self.role,
            Role::CheckBox
                | Role::Switch
                | Role::RadioButton
                | Role::MenuItemCheckBox
                | Role::MenuItemRadio
        );
        let disabled = self.disabled;
        let holding = (!disabled && self.on_click.is_some()).then(Holding::default);
        // Keeps a press on it, with what it does in this frame.
        let press = holding
            .clone()
            .zip(self.on_click.clone())
            .map(|(holding, action)| {
                move |down: &MouseDownEvent, _: &mut Window, _: &mut App| {
                    holding.replace(Some(Held {
                        down: down.clone(),
                        action: action.clone(),
                    }));
                }
            });
        let mut el = self.base;
        // The ring, drawn outside the corners the host gave it while it's focused from the
        // keyboard.
        let show_ring = self.ring && !disabled && focus_visible(&focus, window);
        let radius = el
            .style()
            .corner_radii
            .top_left
            .map(|r| r.to_pixels(window.rem_size()))
            .unwrap_or_default();
        let border = el
            .style()
            .border_widths
            .top
            .map(|b| b.to_pixels(window.rem_size()))
            .unwrap_or_default();
        // The host's cursor, if it chose one; otherwise a pointing hand while it can be pressed.
        let host_cursor = el.style().mouse_cursor.is_some();
        el = el.role(self.role);
        crate::a11y::audit("Press", self.role, self.label.as_ref());
        if let Some(label) = self.label {
            el = el.aria_label(label);
        }
        if let Some(selected) = self.selected {
            el = if toggles {
                el.aria_toggled(if selected {
                    Toggled::True
                } else {
                    Toggled::False
                })
            } else {
                el.aria_selected(selected)
            };
        }
        let el = if disabled {
            // No presses, and a press doesn't fall through to what's behind it. It isn't a tab
            // stop; but if it had the focus when it was disabled (a keyboard press on the last
            // Next), it keeps it until Tab moves on from here, as a browser's button does.
            let focused = focus.is_focused(window);
            el.when(focused, |el| el.track_focus(&focus.clone().tab_stop(false)))
                .block_mouse_except_scroll()
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
        } else {
            // The hit square, if it's to be bigger than what's drawn: an invisible square
            // centred on it that presses it too.
            // The hit area, where it's to be bigger than what's drawn: max(width, side) by
            // max(height, side), centred. Its size isn't known here, so it's three invisible
            // centred rectangles whose union is exactly that: the full width by `side`, `side` by
            // the full height, and `side` by `side`.
            let hit: Vec<_> = self
                .min_hit
                .map(|side| {
                    let f = self.on_click.clone().zip(press.clone());
                    let id = self.id.clone();
                    (0..3)
                        .map(|i| {
                            let f = f.clone();
                            let el = div()
                                .id(ElementId::NamedChild(
                                    std::sync::Arc::new(id.clone()),
                                    format!("hit{i}").into(),
                                ))
                                .absolute();
                            let el = match i {
                                0 => el
                                    .left_0()
                                    .right_0()
                                    .top(relative(0.5))
                                    .mt(-side / 2.)
                                    .h(side),
                                1 => el
                                    .top_0()
                                    .bottom_0()
                                    .left(relative(0.5))
                                    .ml(-side / 2.)
                                    .w(side),
                                _ => el
                                    .left(relative(0.5))
                                    .top(relative(0.5))
                                    .ml(-side / 2.)
                                    .mt(-side / 2.)
                                    .size(side),
                            };
                            el.when(!host_cursor, |el| el.cursor_pointer()).when_some(
                                f,
                                |el, (f, press)| {
                                    el.on_mouse_down(MouseButton::Left, press).on_click(
                                        move |event, window, cx| {
                                            cx.stop_propagation();
                                            f(event, window, cx)
                                        },
                                    )
                                },
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            el.track_focus(&focus.tab_stop(self.tab_stop))
                .when(!self.focus_on_press, |el| {
                    // A press doesn't move the focus here (GPUI's own focus-on-press checks it).
                    el.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                })
                .when(!hit.is_empty(), |el| el.relative().children(hit))
                .when(!host_cursor, |el| el.cursor_pointer())
                .when(show_ring, |el| {
                    hold_ring(el).child(ring_outside(ring, radius, border))
                })
                .when_some(self.on_click.zip(press), |el, (f, press)| {
                    el.on_mouse_down(MouseButton::Left, press)
                        .on_click(move |event, window, cx| {
                            cx.stop_propagation();
                            f(event, window, cx)
                        })
                })
        };
        Clicked {
            inner: crate::a11y::Disabled::new(el, disabled),
            holding,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui::{
        AppContext as _, Context, Entity, Modifiers, PlatformInput, Render, TestAppContext,
        VisualTestContext,
    };

    use super::*;

    /// Rows of controls, 40 high, each logging its item's name when it's clicked; `above` pushes
    /// them down, as something that loads over them does.
    struct Page {
        above: f32,
        /// The items, in order. A row's id is its place, as a list's often is.
        items: Vec<&'static str>,
        disabled: bool,
        /// The rows in a card that's a control too, 300 high, which doesn't move.
        in_card: bool,
        draggable: bool,
        /// A popup that takes the pointer lies over it all.
        covered: bool,
        clicks: Rc<RefCell<Vec<(&'static str, ClickEvent)>>>,
    }

    struct Dragged;

    impl Render for Dragged {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let log = |item: &'static str| {
                let clicks = self.clicks.clone();
                move |e: &ClickEvent, _: &mut Window, _: &mut App| {
                    clicks.borrow_mut().push((item, e.clone()))
                }
            };
            let rows = self.items.iter().enumerate().map(|(i, item)| {
                Press::new(("row", i))
                    .accessibility_label(*item)
                    .debug_selector(move || format!("row-{i}"))
                    .flex_none()
                    .w_full()
                    .h(px(40.))
                    .disabled(self.disabled)
                    .when(self.draggable, |row| {
                        row.on_drag((), |_, _, _, cx| cx.new(|_| Dragged))
                    })
                    .on_click(log(item))
            });
            let column = [div().flex_none().h(px(self.above)).into_any_element()]
                .into_iter()
                .chain(rows.map(IntoElement::into_any_element));
            let popup = div().absolute().top_0().left_0().size(px(300.)).occlude();
            let page = div()
                .w(px(200.))
                .flex()
                .flex_col()
                .when(self.covered, |page| page.child(gpui::deferred(popup)));
            if self.in_card {
                page.child(
                    Press::new("card")
                        .accessibility_label("card")
                        .w_full()
                        .h(px(300.))
                        .flex()
                        .flex_col()
                        .on_click(log("card"))
                        .children(column),
                )
            } else {
                page.children(column)
            }
        }
    }

    fn page(cx: &mut TestAppContext) -> (Entity<Page>, &mut VisualTestContext) {
        cx.update(crate::init);
        cx.add_window_view(|_, _| Page {
            above: 0.,
            items: vec!["a", "b", "c"],
            disabled: false,
            in_card: false,
            draggable: false,
            covered: false,
            clicks: Rc::default(),
        })
    }

    /// Changes the page and draws it, as an answer that comes in the middle of a press does.
    fn change(page: &Entity<Page>, cx: &mut VisualTestContext, f: impl FnOnce(&mut Page)) {
        page.update(cx, |page, cx| {
            f(page);
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn down(cx: &mut VisualTestContext, row: &'static str) -> gpui::Point<Pixels> {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let at = cx.debug_bounds(row).expect("the row is drawn").center();
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        at
    }

    fn up(cx: &mut VisualTestContext, at: gpui::Point<Pixels>) {
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    }

    fn clicked(page: &Entity<Page>, cx: &mut VisualTestContext) -> Vec<&'static str> {
        page.read_with(cx, |p, _| {
            p.clicks.borrow().iter().map(|(i, _)| *i).collect()
        })
    }

    #[gpui::test]
    fn a_click_counts_for_what_it_began_on_though_it_moved(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        // Down out from under the pointer, with nothing there now.
        let at = down(cx, "row-0");
        change(&page, cx, |p| p.above = 200.);
        up(cx, at);
        assert_eq!(clicked(&page, cx), ["a"]);
        // The next click is its own.
        let at = down(cx, "row-1");
        up(cx, at);
        assert_eq!(clicked(&page, cx), ["a", "b"]);
        // A release that nothing was pressed before is no click.
        change(&page, cx, |p| p.above = 0.);
        up(cx, at);
        assert_eq!(clicked(&page, cx), ["a", "b"]);
    }

    #[gpui::test]
    fn only_the_first_is_clicked_when_another_lies_under_the_pointer(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        let at = down(cx, "row-1");
        // The first row is there now.
        change(&page, cx, |p| p.above = 40.);
        assert!(cx.debug_bounds("row-0").unwrap().contains(&at));
        up(cx, at);
        assert_eq!(clicked(&page, cx), ["b"]);
    }

    #[gpui::test]
    fn it_does_what_it_did_in_the_frame_it_was_pressed_in(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        let at = down(cx, "row-1");
        // Its place holds another item now, further down.
        change(&page, cx, |p| (p.above, p.items) = (100., vec!["b", "c"]));
        up(cx, at);
        assert_eq!(clicked(&page, cx), ["b"]);
    }

    #[gpui::test]
    fn one_in_another_is_clicked_alone(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        change(&page, cx, |p| p.in_card = true);
        // The row moved from under the pointer; the card it's in is still there.
        let at = down(cx, "row-0");
        change(&page, cx, |p| p.above = 100.);
        up(cx, at);
        assert_eq!(clicked(&page, cx), ["a"]);
    }

    #[gpui::test]
    fn moving_the_pointer_away_still_lets_go(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        for above in [0., 200.] {
            let at = down(cx, "row-0");
            change(&page, cx, |p| p.above += above);
            up(
                cx,
                at + point(px(0.), px(if above == 0. { 300. } else { 60. })),
            );
            assert_eq!(clicked(&page, cx), Vec::<&str>::new(), "moved {above}");
        }
        // Where it went down, but for a tremble.
        let at = down(cx, "row-0");
        change(&page, cx, |p| p.above = 0.);
        up(cx, at + point(px(2.), px(-2.)));
        assert_eq!(clicked(&page, cx), ["a"]);
    }

    #[gpui::test]
    fn one_thats_disabled_or_gone_by_the_release_isnt_clicked(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        let at = down(cx, "row-2");
        change(&page, cx, |p| (p.above, p.disabled) = (100., true));
        up(cx, at);
        // Not either when it's enabled again before the release.
        change(&page, cx, |p| (p.above, p.disabled) = (0., false));
        let at = down(cx, "row-2");
        change(&page, cx, |p| (p.above, p.disabled) = (100., true));
        change(&page, cx, |p| p.disabled = false);
        up(cx, at);
        assert_eq!(clicked(&page, cx), Vec::<&str>::new(), "disabled");
        change(&page, cx, |p| p.above = 0.);
        let at = down(cx, "row-2");
        change(&page, cx, |p| (p.above, p.items) = (100., vec!["a"]));
        up(cx, at);
        assert_eq!(clicked(&page, cx), Vec::<&str>::new(), "gone");
    }

    /// A popup that opened over it as it was pressed (a menu does) has the release: the control
    /// is where it was, and closing the popup again isn't what was asked.
    #[gpui::test]
    fn one_thats_covered_by_the_release_isnt_clicked(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        let at = down(cx, "row-0");
        change(&page, cx, |p| p.covered = true);
        up(cx, at);
        assert_eq!(clicked(&page, cx), Vec::<&str>::new());
    }

    #[gpui::test]
    fn a_drag_stays_a_drag(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        change(&page, cx, |p| p.draggable = true);
        let at = down(cx, "row-0");
        cx.simulate_mouse_move(
            at + point(px(30.), px(0.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.update(|_, cx| assert!(cx.has_active_drag()));
        change(&page, cx, |p| p.above = 200.);
        // Dropped where it was picked up.
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
        up(cx, at);
        assert_eq!(clicked(&page, cx), Vec::<&str>::new());
    }

    /// A host may ask, in the action, which of the system's events it's handling. The release
    /// is, moved or not: the action runs as it's dispatched, once, with the two events as they
    /// came.
    #[gpui::test]
    fn the_action_runs_in_the_release_with_its_events(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        for above in [0., 200.] {
            page.update(cx, |p, _| p.clicks.borrow_mut().clear());
            let at = down(cx, "row-0");
            change(&page, cx, |p| p.above += above);
            let ran = Rc::new(Cell::new(0));
            let release = MouseUpEvent {
                button: MouseButton::Left,
                position: at + point(px(1.), px(0.)),
                modifiers: Modifiers::shift(),
                click_count: 1,
            };
            cx.update(|window, cx| {
                window.dispatch_event(PlatformInput::MouseUp(release.clone()), cx);
                ran.set(page.read(cx).clicks.borrow().len());
            });
            assert_eq!(ran.get(), 1, "moved {above}");
            let clicks = page.read_with(cx, |p, _| p.clicks.borrow().clone());
            let ClickEvent::Mouse(click) = &clicks[0].1 else {
                panic!("a mouse's click")
            };
            assert_eq!(clicks[0].1.mouse_position(), Some(release.position));
            assert_eq!(click.down.position, at);
            assert_eq!(click.up.modifiers, release.modifiers);
        }
    }
}
