//! What a card needs from the app it's in, and what it hands back: the [`CardHost`] trait
//! (theme, image bytes, icons, and where a press's message or link goes), [`CardEvent`]s for
//! anyone subscribed, and the [`Limits`] the renderer holds every card to.

use std::sync::Arc;

use gpui::{App, Image, SharedString, WeakEntity};

use crate::CardTheme;
use crate::openui::{Action, ImageSrc, Link, LinkKind, Store};
use crate::view::CardView;

/// The app around a card. The card calls these, never anything else: it makes no network
/// request, opens nothing and sends nothing itself. (The one thing a default here opens is a
/// phone number or an email address, in the platform's app for it: see
/// [`open_url`](Self::open_url).)
///
/// Every call comes after the card's own update has finished (deferred), so an implementation
/// may update the card, or anything else, from inside it.
pub trait CardHost: 'static {
    /// The card's look. Called on every draw, so a host whose look changes (light and dark,
    /// zoom) returns the current one and calls [`CardView::refresh`].
    fn theme(&self, cx: &App) -> CardTheme;

    /// Send `text` to the agent as the user's message: what a press with @ToAssistant (or a
    /// button without an action) says, with any context and the form's values as JSON below
    /// the words, as OpenUI's web renderer writes it. Every field of the form is there as it's
    /// drawn, changed or not ([`Field::shown`](crate::openui::Field::shown)); a press outside a
    /// form says every field of the card.
    fn send(&self, text: &str, cx: &mut App);

    /// Open a web page the user pressed: what the default [`open_url`](Self::open_url) does
    /// with an http or https link (one with no user name or password in it).
    fn open_link(&self, link: &Link, cx: &mut App);

    /// Every link a card opens (@OpenUrl, or a link in Markdown) comes here, checked
    /// ([`Link::parse`]): a web page, a `tel:` phone number or a `mailto:` email address, by
    /// [`Link::kind`]. Anything else was dropped before this.
    ///
    /// By default a web page goes to [`open_link`](Self::open_link), and a phone number or an
    /// email address opens in the platform's app for it (`App::open_url`: the phone or
    /// FaceTime, the mail app). Override it to decide for every kind: to call through the
    /// host's own phone feature, say, or to copy a number on a device that can't call.
    fn open_url(&self, link: &Link, cx: &mut App) {
        match link.kind() {
            LinkKind::Web => self.open_link(link, cx),
            LinkKind::Phone | LinkKind::Email => cx.open_url(link.as_str()),
        }
    }

    /// The bytes of a card's image, by the reference the card wrote ([`ImageSrc::as_str`]).
    /// Return [`ImageLoad::Ready`] at once, or [`ImageLoad::Pending`] and later
    /// [`ImageReply::deliver`]; [`ImageLoad::Refused`] (the default) shows the image's alt
    /// text. The host decides which references it serves: [`ImageSrc::same_origin`] helps
    /// with the common case of images from the host's own server. Asked once per reference
    /// per card.
    fn image(&self, src: &ImageSrc, reply: ImageReply, cx: &mut App) -> ImageLoad {
        let _ = (src, reply, cx);
        ImageLoad::Refused
    }

    /// The asset path of an SVG icon for a Lucide icon name a card wrote ("calendar",
    /// "circle-check"), or None to draw none. [`lucide_icon`](crate::lucide_icon) finds names
    /// in gpui-core's bundled Lucide set, for a host that serves gpui-core's `Icons`.
    fn icon(&self, name: &str, cx: &App) -> Option<SharedString> {
        let _ = (name, cx);
        None
    }

    /// Calls one of the card's tools: a `Query()` to draw from or a `Mutation()` pressed, by
    /// the tool's name as the card wrote it, with its arguments (a JSON object). Return true
    /// and later [`ToolReply::deliver`] the answer: the tool's result as the card reads it
    /// (for an MCP tool, [`mcp_result`](crate::openui::mcp_result) of its `tools/call` result),
    /// or why it failed. False (the default) says this host runs no tools: a Query keeps its
    /// defaults, a Mutation fails. Which tools a card may name, and what they reach, is
    /// entirely the host's to decide: a card's program is hostile content.
    fn call_tool(
        &self,
        tool: &str,
        args: &serde_json::Value,
        reply: ToolReply,
        cx: &mut App,
    ) -> bool {
        let _ = (tool, args, reply, cx);
        false
    }

    /// Called while drawing for each region that scrolls its content sideways (a wide table,
    /// a code block, a carousel) or clips its own text (an input), with the debug selector the
    /// region carries. A host's overflow test can leave the glyphs inside those bounds alone.
    fn scroller(&self, selector: &str) {
        let _ = selector;
    }

    /// The card's state changed (a field edited, a $variable set by a press). A host that
    /// keeps cards' state across redraws of its list saves [`CardView::store`] here.
    fn changed(&self, store: &Store, cx: &mut App) {
        let _ = (store, cx);
    }

    /// Whether a text value in a card is something to copy with a click or a tap: a phone
    /// number, an email address, a street address, by the host's own detector. `text` is the
    /// value as the person reads it, trimmed (a value in Markdown without its marks), and the
    /// whole of it is what's copied. True makes it a button (labelled "Copy" and the text) that
    /// a click, a tap, or Enter or Space puts on the clipboard, then calls
    /// [`copied`](Self::copied).
    ///
    /// Asked while drawing, so keep it quick, for the text values of a card header, Text and
    /// BoldText, TextContent and MarkDownRenderer (one paragraph with no link), an inline
    /// header, an entity list's sides, a list item's title and subtitle, IconText and
    /// ImageText, a table's text cells, a context card's title and text, and a bare string;
    /// never for text inside something pressable (a button, a list item or a card with an
    /// action), nor one longer than 500 bytes. Default: nothing is.
    fn copyable(&self, text: &str, cx: &App) -> bool {
        let _ = (text, cx);
        false
    }

    /// A press copied `text` to the clipboard: show the person it did ("Copied").
    fn copied(&self, text: &str, cx: &mut App) {
        let _ = (text, cx);
    }
}

/// An image's bytes, or why there are none yet.
#[derive(Clone)]
pub enum ImageLoad {
    /// The image, encoded (PNG, JPEG, GIF, WebP, SVG...): `Image::from_bytes(format, bytes)`.
    Ready(Arc<Image>),
    /// On its way: the host calls [`ImageReply::deliver`] when it has it.
    Pending,
    /// Not shown: the card draws the image's alt text in its place.
    Refused,
}

/// Where a pending image goes when the host has it.
#[derive(Clone)]
pub struct ImageReply {
    pub(crate) view: WeakEntity<CardView>,
    pub(crate) src: ImageSrc,
}

impl ImageReply {
    /// The reference this reply is for.
    pub fn src(&self) -> &ImageSrc {
        &self.src
    }

    /// Hands the card its image (or None: it couldn't be had, so the alt text stays). Safe to
    /// call from anywhere on the main thread, at any time; a card that's gone ignores it.
    pub fn deliver(self, image: Option<Arc<Image>>, cx: &mut App) {
        cx.defer(move |cx| {
            let _ = self
                .view
                .update(cx, |v, cx| v.image_arrived(self.src, image, cx));
        });
    }
}

/// Where a tool's answer goes ([`CardHost::call_tool`]).
pub struct ToolReply {
    pub(crate) view: WeakEntity<CardView>,
    pub(crate) call: ToolPending,
}

/// What a call was for.
#[derive(Clone)]
pub(crate) enum ToolPending {
    Query {
        statement: String,
        key: String,
    },
    Mutation {
        statement: String,
        then: Action,
        words: String,
        form: Option<String>,
    },
}

/// What a tool is called for: to draw from (a `Query`, which should only read) or because
/// a press ran a `Mutation`. A host may refuse a Query of a tool that changes things.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind {
    Query,
    Mutation,
}

impl ToolKind {
    /// "query" or "mutation".
    pub fn as_str(self) -> &'static str {
        match self {
            ToolKind::Query => "query",
            ToolKind::Mutation => "mutation",
        }
    }
}

impl ToolReply {
    /// Whether the call is a Query's or a Mutation's.
    pub fn kind(&self) -> ToolKind {
        match self.call {
            ToolPending::Query { .. } => ToolKind::Query,
            ToolPending::Mutation { .. } => ToolKind::Mutation,
        }
    }

    /// Hands the card a tool's answer, or why it failed. Safe to call from anywhere on the
    /// main thread, at any time, once; a card that's gone, or has moved on to other
    /// arguments, ignores it.
    pub fn deliver(self, answer: Result<serde_json::Value, String>, cx: &mut App) {
        cx.defer(move |cx| {
            let _ = self
                .view
                .update(cx, |v, cx| v.tool_answered(self.call, answer, cx));
        });
    }
}

/// What a card tells anyone subscribed to it (`cx.subscribe(&card, ...)`), besides its host.
#[derive(Clone, Debug, PartialEq)]
pub enum CardEvent {
    /// Send this to the agent as the user's message (also [`CardHost::send`]).
    Send(String),
    /// Open this link: a web page, a phone number or an email address (also
    /// [`CardHost::open_url`]).
    Open(Link),
    /// The card's state changed (also [`CardHost::changed`]).
    Changed,
    /// This text value was copied to the clipboard (also [`CardHost::copied`]).
    Copied(String),
}

/// What one card may draw at most, on top of the parser's own caps (the `MAX_` constants in
/// [`openui`](crate::openui)). Past these, a note says what was left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Rows of a table drawn; the rest are counted in a note under it.
    pub table_rows: usize,
    /// Rows of an editable table drawn.
    pub editable_rows: usize,
    /// Points per series a chart may have; a bigger chart shows a note instead.
    pub chart_points: usize,
    /// Series a chart may have.
    pub chart_series: usize,
    /// Images a gallery draws.
    pub gallery_images: usize,
    /// Items drawn in one list, tag block, entity list or card block.
    pub list_items: usize,
    /// Characters of one code block drawn.
    pub code_chars: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            table_rows: 200,
            editable_rows: 100,
            chart_points: 400,
            chart_series: 12,
            gallery_images: 24,
            list_items: 100,
            code_chars: 20_000,
        }
    }
}
