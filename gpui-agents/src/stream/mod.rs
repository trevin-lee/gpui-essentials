//! [`StreamingMarkdown`]: an agent's reply drawn as it's written, a delta at a time.

mod doc;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::*;
use gpui_core::text::{CodeBlock, MATH_LANGUAGE, TextView, TextViewStyle};
use gpui_core::{ActiveTheme as _, Press};

use crate::draw::{Glyph, GlyphElement};
use doc::{Doc, display, trim_blank_lines};

type OnLink = Rc<dyn Fn(&str, &Modifiers, &mut Window, &mut App)>;
type OnLinkMenu = Rc<dyn Fn(&str, Point<Pixels>, &mut Window, &mut App) -> bool>;
type CopyLook = Rc<dyn Fn(bool, &mut Window, &mut App) -> AnyElement>;

/// How long a code block's Copy button says "Copied".
const COPIED_FOR: Duration = Duration::from_millis(1500);

/// Apple's minimum touch target, in points per side.
const TOUCH_HIT: f32 = 44.;

/// An agent's reply in Markdown, drawn as it streams in: the host makes one when a reply starts
/// (a chat server's draft), feeds it the text as it comes ([`append`](Self::append), or
/// [`replace`](Self::replace) with the whole draft), and [`end`](Self::end)s or
/// [`finish`](Self::finish)es it. It sends, fetches and opens nothing: the host brings the text
/// and handles links.
///
/// It draws with one gpui-core [`TextView`] of keyed sources ([`TextView::blocks`]): each block
/// of the Markdown that's finished (a paragraph, a list, a code block, a table) is a source of
/// its own, and the open last block is the last, in the [`TextViewStyle`] and the text colour,
/// size and font of what's around it. It's drawn, spaced, selected and copied as a single
/// TextView of the same text. A finished block keeps its layout; on each delta only the open
/// last block is read and laid out again, so a delta costs about the same at the end of a long
/// reply as at its start.
///
/// While it's being written:
/// - a steady caret sits after the text's last character, in the text's colour. It's drawn, not
///   laid out, and doesn't blink: nothing draws while no text comes.
/// - what's open on the last line is closed for now (`**bold`, `` `code ``), so the words
///   being written show as they'll end up and nothing after them flips and back; a link being
///   written shows as its words, an open code fence as code, and a line of only Markdown marks
///   (`1.`, `#`, a table's first row) waits for its words.
/// - its height only grows: if the open block lays out shorter for a moment, the space is kept.
///
/// Text can be selected across blocks, and a selection in the finished blocks stays while the
/// draft goes on being written.
///
/// Each code block has a Copy button in its top-right corner, as a card's code block has: shown
/// while the pointer is over the block, and always for touch ([`touch`](Self::touch)). It
/// copies the code without its fences, what's there so far in a code block being written, and
/// says "Copied" for a moment.
pub struct StreamingMarkdown {
    id: SharedString,
    style: TextViewStyle,
    selectable: bool,
    on_link: Option<OnLink>,
    on_link_menu: Option<OnLinkMenu>,
    doc: Doc,
    writing: bool,
    /// The text changed since the blocks were last worked out.
    dirty: bool,
    /// The open tail as drawn, under its key: empty while the draft is written and nothing open
    /// shows yet, none once it has ended with nothing open.
    tail: Option<(u64, SharedString)>,
    /// The width the content was last laid out at, and the tallest it's been at that width.
    tallest: Rc<Cell<(Pixels, Pixels)>>,
    /// Times the open tail was read again, for [`StreamStats`].
    tail_reads: usize,
    /// Whether it's used with a finger: Copy buttons always show and take 44-point presses.
    touch: bool,
    /// The code block just copied (its source's key and its place in it), while it says so.
    copied: Option<(u64, usize)>,
    /// Takes `copied` away.
    copied_timer: Option<Task<()>>,
    /// The host's own look for the Copy button ([`copy_button`](Self::copy_button)).
    copy_look: Option<CopyLook>,
}

/// What a [`StreamingMarkdown`] has done, for tests and benchmarks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamStats {
    /// Blocks settled now.
    pub settled: usize,
    /// Blocks ever made. Each is made once, when it settles, and from then on keeps its key in
    /// the TextView, and so its layout, so this stays at about `settled` however many deltas
    /// come.
    pub made: usize,
    /// Times the open tail was read again (once a frame with new text at most).
    pub tail_reads: usize,
    /// Bytes settling read again to find where blocks end: about twice each settled block's
    /// length, however the text came, as only a line that could end the open block is checked.
    pub reread: usize,
}

impl StreamingMarkdown {
    /// An empty draft, being written. `id` prefixes its TextView's element id: give each its own
    /// (the draft's id).
    pub fn new(id: impl Into<SharedString>) -> StreamingMarkdown {
        StreamingMarkdown {
            id: id.into(),
            style: TextViewStyle::default(),
            selectable: false,
            on_link: None,
            on_link_menu: None,
            doc: Doc::default(),
            writing: true,
            dirty: true,
            tail: None,
            tallest: Rc::default(),
            tail_reads: 0,
            touch: crate::theme::is_mobile(),
            copied: None,
            copied_timer: None,
            copy_look: None,
        }
    }

    /// Whether it's used with a finger (by default on iOS and Android): its code blocks' Copy
    /// buttons always show, rather than on hover, and take presses across 44 points.
    pub fn touch(mut self, touch: bool) -> StreamingMarkdown {
        self.touch = touch;
        self
    }

    /// The code blocks' Copy button drawn the host's way, so it matches the host's own buttons:
    /// `f` is given whether the block was just copied (to say "Copied") and returns the button's
    /// look. The crate still places it in the block's corner, shows it on hover (always for a
    /// finger), names it "Copy" for assistive tech and copies on a press.
    pub fn copy_button(
        mut self,
        f: impl Fn(bool, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> StreamingMarkdown {
        self.copy_look = Some(Rc::new(f));
        self
    }

    /// The Markdown's layout: the same style the host draws its finished messages with.
    pub fn style(mut self, style: TextViewStyle) -> StreamingMarkdown {
        self.style = style;
        self
    }

    /// Whether its text can be selected with the pointer and copied, as
    /// [`TextView::selectable`].
    pub fn selectable(mut self, selectable: bool) -> StreamingMarkdown {
        self.selectable = selectable;
        self
    }

    /// Called with a link's address when it's pressed, as [`TextView::on_link_click`]. The
    /// address is what the agent wrote, whatever its scheme: check it before opening anything.
    /// [`Link::parse`](crate::openui::Link::parse) takes what a card would open (a web page, a
    /// `tel:` number or a `mailto:` address) and [`Link::kind`](crate::openui::Link::kind) says
    /// which, as a card's [`CardHost::open_url`](crate::CardHost::open_url) gets them.
    pub fn on_link_click(
        mut self,
        f: impl Fn(&str, &Modifiers, &mut Window, &mut App) + 'static,
    ) -> StreamingMarkdown {
        self.on_link = Some(Rc::new(f));
        self
    }

    /// Called with a link's address and where the pointer is when a link is right-clicked or
    /// long-pressed, as [`TextView::on_link_menu`]: true when the host took it. The address is
    /// unchecked, as [`on_link_click`](Self::on_link_click)'s is.
    pub fn on_link_menu(
        mut self,
        f: impl Fn(&str, Point<Pixels>, &mut Window, &mut App) -> bool + 'static,
    ) -> StreamingMarkdown {
        self.on_link_menu = Some(Rc::new(f));
        self
    }

    /// A new style (the host's theme changed): every block lays out again once.
    pub fn set_style(&mut self, style: TextViewStyle, cx: &mut Context<Self>) {
        self.style = style;
        cx.notify();
    }

    /// Adds text to the end of the draft: a delta, Markdown cut anywhere. Ignored once the
    /// draft has ended.
    pub fn append(&mut self, text: &str, cx: &mut Context<Self>) {
        if !self.writing || text.is_empty() {
            return;
        }
        self.doc.append(text);
        self.changed(cx);
    }

    /// The whole draft so far, in place of what it had (a reconnect mid-reply). What it shares
    /// with the text before stays laid out. Ignored once the draft has ended.
    pub fn replace(&mut self, text: &str, cx: &mut Context<Self>) {
        if !self.writing || text == self.doc.text {
            return;
        }
        self.doc.replace(text);
        self.changed(cx);
    }

    /// The draft is finished: the caret goes and the text stays as it is, Markdown read as
    /// written (what was open stays open, as it would be in a message of the same text).
    pub fn end(&mut self, cx: &mut Context<Self>) {
        if self.writing {
            self.writing = false;
            self.changed(cx);
        }
    }

    /// Ends the draft with its message's text, which may differ from the draft's: a reply
    /// split into several messages begins with one that's shorter, and a message's text can be
    /// tidied. Blocks the two share stay as they are, laid out where they were; only what
    /// differs is read and laid out again. With the same text, nothing moves: the caret goes.
    ///
    /// The height can only shrink here: by what the message leaves out, and by any space kept
    /// while the draft was being written (see [`StreamingMarkdown`]).
    pub fn finish(&mut self, text: &str, cx: &mut Context<Self>) {
        if text != self.doc.text {
            self.doc.replace(text);
        }
        self.writing = false;
        self.changed(cx);
    }

    /// The text so far.
    pub fn text(&self) -> &str {
        &self.doc.text
    }

    /// Whether the draft is still being written (not ended or finished).
    pub fn is_writing(&self) -> bool {
        self.writing
    }

    /// What it has done, for tests and benchmarks.
    #[doc(hidden)]
    pub fn stats(&self) -> StreamStats {
        StreamStats {
            settled: self.doc.blocks.len(),
            made: self.doc.made,
            tail_reads: self.tail_reads,
            reread: self.doc.reread,
        }
    }

    /// Works out the blocks now, as the next frame would, without the open tail: for
    /// benchmarks. True when settling has more to do, which the next frame would carry on.
    #[doc(hidden)]
    pub fn settle_now(&mut self) -> bool {
        if self.writing {
            self.doc.settle()
        } else {
            self.doc.restore()
        }
    }

    /// The open tail as it's drawn now (closed for now), for tests.
    #[doc(hidden)]
    pub fn shown_tail(&self) -> Option<SharedString> {
        self.tail.as_ref().map(|(_, s)| s.clone())
    }

    /// The settled blocks' text, from the start of the draft, for tests.
    #[doc(hidden)]
    pub fn settled_text(&self) -> &str {
        &self.doc.text[..self.doc.settled]
    }

    /// Copies a code block's code, and says so for a moment.
    fn copy(&mut self, at: (u64, usize), code: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
        self.copied = Some(at);
        self.copied_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPIED_FOR).await;
            this.update(cx, |this, cx| {
                this.copied = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.dirty = true;
        cx.notify();
    }

    /// Works out the blocks and the tail after the text changed: once a frame at most, however
    /// many deltas came since the last. Settling reads a bounded amount a frame; true when it
    /// has more to do, in the next frame.
    fn update(&mut self) -> bool {
        if !self.dirty {
            return false;
        }
        let more = if self.writing {
            self.doc.settle()
        } else {
            self.doc.restore()
        };
        self.dirty = more;
        let tail = self.doc.tail();
        let source = if self.writing {
            display(tail)
        } else {
            trim_blank_lines(tail).to_string()
        };
        self.tail_reads += 1;
        // While it's written, an empty tail is still the last source, so the TextView puts the
        // caret after the last character before it (at the start with no text at all). Once
        // ended, nothing open is nothing drawn.
        self.tail = (self.writing || !source.is_empty())
            .then(|| (self.doc.tail_key() as u64, source.into()));
        more
    }
}

impl Render for StreamingMarkdown {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.update() {
            window.request_animation_frame();
        }
        let writing = self.writing;
        let sources = self
            .doc
            .blocks
            .iter()
            .map(|b| (b.key as u64, b.source.clone()))
            .chain(self.tail.clone());
        let mut view = TextView::blocks(ElementId::Name(format!("{}/md", self.id).into()), sources)
            .style(self.style.clone())
            .selectable(self.selectable)
            .trailing_caret(writing.then(|| window.text_style().color));
        if let Some(f) = self.on_link.clone() {
            view = view.on_link_click(move |url, m, window, cx| f(url, m, window, cx));
        }
        if let Some(f) = self.on_link_menu.clone() {
            view = view.on_link_menu(move |url, at, window, cx| f(url, at, window, cx));
        }
        let copy = CopyButton {
            id: self.id.clone(),
            this: cx.entity().downgrade(),
            copied: self.copied,
            touch: self.touch,
            style: self.style.code_block.clone(),
            look: self.copy_look.clone(),
        };
        view = view.code_block_overlay(move |code, window, cx| copy.over(code, window, cx));
        // While it's being written its height never goes down: the tallest it's been at this
        // width is kept.
        let (_, tallest) = self.tallest.get();
        let seen = self.tallest.clone();
        let content = div()
            .relative()
            .w_full()
            .min_w_0()
            .child(view)
            .when(writing, |d| {
                d.child(
                    canvas(
                        move |b, _, _| {
                            let (w, h) = seen.get();
                            let h = if w == b.size.width { h } else { px(0.) };
                            seen.set((b.size.width, h.max(b.size.height)));
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
            });
        let sel = format!("{}:draft", self.id);
        div()
            .debug_selector(move || sel)
            .w_full()
            .min_w_0()
            .when(writing, |d| d.min_h(tallest))
            .child(content)
    }
}

/// What a code block's Copy button needs, for the TextView to draw over each code block.
struct CopyButton {
    id: SharedString,
    this: WeakEntity<StreamingMarkdown>,
    copied: Option<(u64, usize)>,
    touch: bool,
    /// The code blocks' box and text, for the button's colours.
    style: StyleRefinement,
    /// The host's look, in place of the crate's.
    look: Option<CopyLook>,
}

impl CopyButton {
    /// The button in the top-right corner of a code block's box, which it's laid out over.
    fn over(&self, code: &CodeBlock, window: &mut Window, cx: &mut App) -> AnyElement {
        let at = (code.key, code.index);
        let copied = self.copied == Some(at);
        // A display equation's button is beside its TeX, in room of its own, so it's always
        // shown (it covers nothing).
        let math = code.language.as_deref() == Some(MATH_LANGUAGE);
        let name = format!("{}/code/{}/{}", self.id, code.key, code.index);
        let group = SharedString::from(format!("{name}/box"));
        let theme = cx.theme();
        let text = self.style.text.color.unwrap_or(window.text_style().color);
        let ground = match &self.style.background {
            Some(Fill::Color(bg)) => bg.as_solid().unwrap_or(theme.muted),
            _ => theme.muted,
        };
        let radius = theme.radius_sm();
        let (this, source) = (self.this.clone(), code.code.clone());
        let id = ElementId::Name(format!("{name}/copy").into());
        let sel = format!("{name}/copy");
        let base = Press::new(id)
            .accessibility_label("Copy")
            .focus_on_press(false)
            .flex_none()
            .debug_selector(move || sel)
            // Hidden until the pointer is over the block, or while it says Copied, or has the
            // focus; always there for a finger.
            .when(!self.touch && !copied && !math, |p| {
                p.opacity(0.)
                    .group_hover(group.clone(), |s| s.opacity(1.))
                    .focus(|s| s.opacity(1.))
            })
            .when(self.touch, |p| p.min_hit(px(TOUCH_HIT)))
            .on_click(move |_, _, cx| {
                this.update(cx, |this, cx| this.copy(at, &source, cx)).ok();
            });
        let press = match &self.look {
            Some(look) => base.child(look(copied, window, cx)),
            None => base
                .flex()
                .items_center()
                .line_height(relative(1.))
                .h(rems(26. / 16.))
                .px(rems(0.5))
                .gap(rems(0.25))
                .rounded(radius)
                .bg(ground)
                .border_1()
                .border_color(Hsla { a: 0.14, ..text })
                .hover(|s| s.bg(Hsla { a: 0.08, ..text }))
                .text_color(text)
                .text_size(rems(0.75))
                .child(GlyphElement::new(
                    if copied { Glyph::Check } else { Glyph::Copy },
                    rems(0.75),
                    text,
                ))
                .child(if copied { "Copied" } else { "Copy" }),
        };
        // Beside a display equation's TeX the button is laid out at its own width (gpui-core
        // keeps that room clear); over any other code block, in its corner.
        if math {
            return div()
                .p(rems(0.5))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(press)
                .into_any_element();
        }
        div()
            .group(group)
            .size_full()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .p(rems(0.5))
                    // A press on the button isn't one on the text below it: it doesn't start a
                    // selection.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(press),
            )
            .into_any_element()
    }
}
