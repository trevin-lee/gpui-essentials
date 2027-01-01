//! Cards driven as a person drives them: a window, the mouse and the keyboard. Every press goes
//! through the card's store, what's left for the host comes back to it, and nothing else
//! happens: no link opened, no message sent, no frame drawn unless something changed.

#![cfg(all(target_os = "macos", feature = "gpui"))]

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use common::*;
use gpui::*;
use gpui_agents::openui::{Link, LinkKind};
use gpui_agents::{CardEvent, CardHost, CardTheme};
use serde_json::json;
// The built-in #[test] (which GPUI's test attribute expands to), not GPUI's, which
// gpui::* brings in.
use std::prelude::v1::test;

#[gpui::test]
fn a_button_hands_its_words_to_the_host(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let (_, cx) = open(cx, &sample("buttons"), &host, Some(400.));
    click(cx, "button:Tell me more");
    // Outside a form a press carries the card's whole state, as the web's does.
    assert_eq!(
        host.sent.borrow().as_slice(),
        [
            "Tell me more\n\n```json\n{\n  \"form\": {\n    \"$a\": 1,\n    \"$b\": \"x\"\n  }\n}\n```"
        ]
    );
    click(cx, "button:Ask");
    let ask = host.sent.borrow()[1].clone();
    assert!(
        ask.starts_with(
            "Explain the second chart\n\n```json\n{\n  \"context\": {\n    \"chart\": 2"
        ),
        "{ask}"
    );
    click(cx, "button:Open docs");
    assert_eq!(
        host.opened.borrow().as_slice(),
        ["https://example.com/docs?x=1#top"]
    );
    assert_eq!(host.sent.borrow().len(), 2, "a link isn't a message");
}

#[gpui::test]
fn only_web_links_reach_the_host(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let (_, cx) = open(cx, &sample("hostile-links"), &host, Some(400.));
    for b in ["JS", "Data", "File", "User", "Relative", "Legacy js"] {
        click(cx, &format!("button:{b}"));
    }
    assert!(
        host.opened.borrow().is_empty(),
        "{:?}",
        host.opened.borrow()
    );
    click(cx, "button:Upper");
    click(cx, "button:Mixed");
    assert_eq!(
        host.opened.borrow().as_slice(),
        ["https://example.com/Path"]
    );
    assert_eq!(host.sent.borrow().as_slice(), ["still sent"]);
    click(cx, "item:Bad link");
    assert_eq!(host.opened.borrow().len(), 1);
}

/// A phone number or an email address, from a button, a legacy action or a link in Markdown,
/// opens in the platform's app (App::open_url) when the host leaves `open_url` as it is; a web
/// page still goes to `open_link`, and a dial code or a mail app's attachment never opens.
#[gpui::test]
fn phone_numbers_and_email_addresses_open_in_the_platforms_app(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let program = r#"root = Stack([Button("Call", @OpenUrl("tel:+1 510 555 0100")), Button("Mail", @OpenUrl("mailto:hi@example.com?subject=Table for two")), Button("Code", @OpenUrl("tel:*21#")), Button("Attach", @OpenUrl("mailto:hi@example.com?attach=/etc/passwd")), Button("Legacy", {type: "open_url", url: "tel:+44 20 7946 0000"}), Button("Web", @OpenUrl("https://example.com/menu")), TextContent("[Call us](tel:+15105550199)")])"#;
    let (card, cx) = open(cx, program, &host, Some(400.));
    let events: Rc<RefCell<Vec<CardEvent>>> = Rc::default();
    let e = events.clone();
    let _sub = cx.update(|_, cx| {
        cx.subscribe(&card, move |_, ev: &CardEvent, _| {
            e.borrow_mut().push(ev.clone())
        })
    });
    click(cx, "button:Call");
    assert_eq!(cx.opened_url().as_deref(), Some("tel:+15105550100"));
    click(cx, "button:Mail");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("mailto:hi@example.com?subject=Table%20for%20two")
    );
    click(cx, "button:Code");
    click(cx, "button:Attach");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("mailto:hi@example.com?subject=Table%20for%20two"),
        "a dial code and an attachment open nothing"
    );
    click(cx, "button:Legacy");
    assert_eq!(cx.opened_url().as_deref(), Some("tel:+442079460000"));
    let link = cx.debug_bounds("t:md:r.c6").expect("the Markdown");
    cx.simulate_click(link.origin + point(px(8.), px(8.)), Modifiers::none());
    draw(cx);
    assert_eq!(cx.opened_url().as_deref(), Some("tel:+15105550199"));
    assert!(
        host.opened.borrow().is_empty(),
        "open_link has only web pages"
    );
    click(cx, "button:Web");
    assert_eq!(
        host.opened.borrow().as_slice(),
        ["https://example.com/menu"]
    );
    assert_eq!(cx.opened_url().as_deref(), Some("tel:+15105550199"));
    let opened: Vec<String> = events
        .borrow()
        .iter()
        .filter_map(|e| match e {
            CardEvent::Open(l) => Some(l.as_str().to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(
        opened,
        [
            "tel:+15105550100",
            "mailto:hi@example.com?subject=Table%20for%20two",
            "tel:+442079460000",
            "tel:+15105550199",
            "https://example.com/menu"
        ]
    );
}

/// A host that decides every link itself, by `open_url`.
struct DecidesLinks {
    inner: Rc<TestHost>,
    urls: RefCell<Vec<(String, LinkKind)>>,
}

impl CardHost for DecidesLinks {
    fn theme(&self, cx: &App) -> CardTheme {
        self.inner.theme(cx)
    }

    fn send(&self, text: &str, cx: &mut App) {
        self.inner.send(text, cx);
    }

    fn open_link(&self, link: &Link, cx: &mut App) {
        self.inner.open_link(link, cx);
    }

    fn open_url(&self, link: &Link, _: &mut App) {
        self.urls
            .borrow_mut()
            .push((link.as_str().to_string(), link.kind()));
    }
}

#[gpui::test]
fn a_host_that_overrides_open_url_decides_every_link(cx: &mut TestAppContext) {
    let inner = TestHost::new(Images::Refuse);
    let host = Rc::new(DecidesLinks {
        inner: inner.clone(),
        urls: RefCell::default(),
    });
    let program = r#"root = Stack([Button("Call", @OpenUrl("tel:+1 510 555 0100")), Button("Web", @OpenUrl("https://example.com/menu")), TextContent("Or write to hi@example.com")])"#;
    let (_, cx) = open_with(cx, program, host.clone(), Some(400.));
    click(cx, "button:Call");
    click(cx, "button:Web");
    // GitHub's Markdown makes a bare address a mailto: link; "Or write to " comes first.
    let md = cx.debug_bounds("t:md:r.c2").expect("the Markdown");
    cx.simulate_click(md.origin + point(px(120.), px(8.)), Modifiers::none());
    draw(cx);
    assert_eq!(
        host.urls.borrow().as_slice(),
        [
            ("tel:+15105550100".to_string(), LinkKind::Phone),
            ("https://example.com/menu".to_string(), LinkKind::Web),
            ("mailto:hi@example.com".to_string(), LinkKind::Email),
        ]
    );
    assert_eq!(cx.opened_url(), None, "nothing opened by the card");
    assert!(inner.opened.borrow().is_empty());
}

/// A step's details are Markdown, as react-ui draws them: its link goes to the host.
#[gpui::test]
fn a_steps_details_are_markdown(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let program = r#"root = Stack([Steps([StepsItem("Sign up", "[Open the form](https://example.com/form) and **fill it in**"), StepsItem("Wait", "A day.")])])"#;
    let (_, cx) = open(cx, program, &host, Some(400.));
    let b = cx
        .debug_bounds("t:md:r.c0.s0.d")
        .expect("the first step's details, as Markdown");
    assert!(drawn(cx, "md:r.c0.s1.d"));
    cx.simulate_click(b.origin + point(px(4.), px(8.)), Modifiers::none());
    draw(cx);
    assert_eq!(
        host.opened.borrow().as_slice(),
        ["https://example.com/form"]
    );
}

/// Where react-ui draws a short text through its InlineMarkdownRenderer (an inline header, an
/// entity list's sides, an option card's label), Markdown in it is drawn as such: its link goes
/// to the host, and an option card with a bold label is still chosen by a press. Text with no
/// Markdown in it is drawn as it always was.
#[gpui::test]
fn short_texts_take_inline_markdown_as_react_ui_does(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let program = r#"root = Stack([InlineHeader("**Due** today", "See [the docs](https://example.com/docs)"), EntityList([{left: "**Rent**", right: "$1,200"}, {left: "Food", right: "$340"}]), InlineHeader("Plain", null), Form("prefs", Buttons([Button("Save")]), [FormControl("Speed", OptionCards("speed", "single", [OptionCard("fast", "**Fast**", "Quick _setup_"), OptionCard("slow", "Slow", null)]))])])"#;
    let (card, cx) = open(cx, program, &host, Some(400.));
    for md in ["md:r.c0.h", "md:r.c0.d", "md:r.c1.r0.l"] {
        assert!(drawn(cx, md), "{md}");
    }
    for plain in ["md:r.c1.r1.l", "md:r.c1.r0.r", "md:r.c2.h"] {
        assert!(!drawn(cx, plain), "{plain} has no Markdown");
    }
    let link = cx.debug_bounds("t:md:r.c0.d").unwrap();
    // "See " then the link.
    cx.simulate_click(link.origin + point(px(60.), px(8.)), Modifiers::none());
    draw(cx);
    assert_eq!(
        host.opened.borrow().as_slice(),
        ["https://example.com/docs"]
    );
    click(cx, "option:**Fast**");
    assert_eq!(
        card.read_with(cx, |c, _| c.store().field(Some("prefs"), "speed")),
        Some(json!("fast"))
    );
}

#[gpui::test]
fn a_markdown_link_goes_to_the_host_and_markdown_copies(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let program = r#"root = Stack([TextContent("[Docs](https://example.com/docs) and more"), TextContent("[Bad](javascript:alert(1)) and more"), MarkDownRenderer("Copy **these** words")])"#;
    let (_, cx) = open(cx, program, &host, Some(400.));
    // The first word of each is its link.
    let first_word = |cx: &mut VisualTestContext, what: &str| {
        let b = cx
            .debug_bounds(Box::leak(format!("t:md:{what}").into_boxed_str()))
            .unwrap_or_else(|| panic!("{what} isn't drawn"));
        b.origin + point(px(4.), px(8.))
    };
    let docs = first_word(cx, "r.c0");
    cx.simulate_click(docs, Modifiers::none());
    draw(cx);
    assert_eq!(
        host.opened.borrow().as_slice(),
        ["https://example.com/docs"]
    );
    let bad = first_word(cx, "r.c1");
    cx.simulate_click(bad, Modifiers::none());
    draw(cx);
    assert_eq!(
        host.opened.borrow().len(),
        1,
        "only web links reach the host"
    );
    // Dragged across, the text is selected, and Cmd-C copies it (as plain text).
    let b = cx.debug_bounds("t:md:r.c2").expect("the Markdown");
    let (from, to) = (
        b.origin + point(px(1.), px(8.)),
        point(b.right() - px(1.), b.origin.y + px(8.)),
    );
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    draw(cx);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    draw(cx);
    key(cx, "cmd-c");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("Copy these words")
    );
    assert!(host.opened.borrow().len() == 1 && host.sent.borrow().is_empty());
}

#[gpui::test]
fn markdown_shows_html_as_text_and_images_as_their_alt_text(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    // An HTML block would swallow the Markdown after it up to a blank line if it were parsed.
    let program = r#"root = Stack([MarkDownRenderer("<div onclick=\"x()\">\n**after** ![cat](https://evil.test/x.png)")])"#;
    let (_, cx) = open(cx, program, &host, Some(600.));
    let b = cx.debug_bounds("t:md:r.c0").expect("the Markdown");
    let (from, to) = (
        b.origin + point(px(1.), px(4.)),
        point(b.right() - px(1.), b.bottom() - px(1.)),
    );
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    draw(cx);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    draw(cx);
    key(cx, "cmd-c");
    let copied = cx
        .read_from_clipboard()
        .and_then(|c| c.text())
        .expect("copied text");
    assert!(copied.starts_with("<div onclick=\"x()\">"), "{copied:?}");
    // The Markdown after it is still Markdown, and the image only its words.
    assert!(copied.ends_with("after cat"), "{copied:?}");
    assert!(host.asked.borrow().is_empty() && host.opened.borrow().is_empty());
}

#[gpui::test]
fn a_press_sets_variables_and_the_card_draws_from_them(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let (card, cx) = open(cx, &sample("syntax-each-actions"), &host, Some(400.));
    assert!(texts(&card, cx).contains("Picked: none (0)"));
    click(cx, "button:Okafor");
    click(cx, "button:Lindqvist");
    assert!(
        texts(&card, cx).contains("Picked: Lindqvist (2)"),
        "{}",
        texts(&card, cx)
    );
    assert!(host.sent.borrow()[0].starts_with("Pick Okafor"));
    assert!(host.changes.get() >= 2, "the host hears of each change");
    click(cx, "button:Start over");
    assert!(texts(&card, cx).contains("Picked: none (0)"));
}

#[gpui::test]
fn a_form_checks_its_rules_then_sends_its_values(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let (card, cx) = open(cx, &sample("form-contact"), &host, Some(400.));
    click(cx, "button:Submit");
    assert!(
        host.sent.borrow().is_empty(),
        "nothing goes while a rule is broken"
    );
    for f in ["name", "email", "country", "message"] {
        assert!(drawn(cx, &format!("error:{f}")), "{f}'s message shows");
    }
    // Typed in, as a person types.
    for (field, text) in [
        ("r.c1/f0", "Ann Lee"),
        ("r.c1/f1", "ann@example.com"),
        ("r.c1/f3", "A message long enough."),
    ] {
        let at = cx
            .debug_bounds(Box::leak(format!("field:t:{field}.field").into_boxed_str()))
            .expect("the field")
            .center();
        cx.simulate_click(at, Modifiers::none());
        draw(cx);
        cx.simulate_input(text);
        draw(cx);
    }
    click(cx, "select:r.c1/f2");
    click(cx, "pick:United Kingdom");
    assert_eq!(
        card.read_with(cx, |c, _| c.store().field(Some("contact"), "country")),
        Some(json!("uk"))
    );
    click(cx, "button:Submit");
    let sent = host.sent.borrow().clone();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(
        sent[0].starts_with("Submit\n\n```json\n{\n  \"form contact\": {"),
        "{}",
        sent[0]
    );
    for want in [
        "Ann Lee",
        "ann@example.com",
        "\"uk\"",
        "A message long enough.",
    ] {
        assert!(sent[0].contains(want), "{want} in {}", sent[0]);
    }
    assert!(!drawn(cx, "error:name"));
    // Cancel isn't primary, so it doesn't check, and it carries the form too.
    click(cx, "button:Cancel");
    assert!(host.sent.borrow()[1].starts_with("Cancel"));
}

/// The JSON under what a press sent, from the fence.
fn told(text: &str) -> serde_json::Value {
    let (_, json) = text.split_once("\n\n```json\n").expect("the values");
    serde_json::from_str(json.trim_end_matches("\n```")).expect("JSON")
}

/// A form pressed with nothing touched says each field as it's drawn: what starts set is set (a
/// required one passes its rule), what's empty is said to be. Then one box unticked: it alone
/// changes.
#[gpui::test]
fn an_untouched_form_says_what_it_shows(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let program = r#"root = Stack([form])
form = Form("trip", Buttons([Button("Go", @ToAssistant("Go"), "primary")]), [a, b, c, d, e, f])
a = FormControl("Seat", RadioGroup("seat", [RadioItem("Window", "", "w"), RadioItem("Aisle", "", "a")], "a", {required: true}))
b = FormControl("Extras", CheckBoxGroup("extras", [CheckBoxItem("Bag", "", "bag", true), CheckBoxItem("Meal", "", "meal")]))
c = FormControl("Legroom", Slider("legroom", "discrete", 0, 10, 2, [4.9]))
d = FormControl("Alerts", SwitchGroup("alerts", [SwitchItem("Email", "", "email", true)]))
e = FormControl("Note", Input("note", "Anything else"))
f = FormControl("With", Chips("with", "multiple", [ChipItem("ann", "Ann"), ChipItem("bo", "Bo")], null, ["bo"]))"#;
    let (card, cx) = open(cx, program, &host, Some(400.));
    click(cx, "button:Go");
    let first = told(&host.sent.borrow()[0]);
    assert_eq!(
        first["form trip"]["trip"],
        json!({
            "seat": {"value": "a"},
            "extras": {"value": {"bag": true, "meal": false}},
            "legroom": {"value": [4]},
            "alerts": {"value": {"email": true}},
            "note": {"value": ""},
            "with": {"value": ["bo"], "componentType": "Chips"},
        })
    );
    click(cx, "choice:Bag");
    click(cx, "chip:Ann");
    click(cx, "button:Go");
    let second = told(&host.sent.borrow()[1]);
    let trip = &second["form trip"]["trip"];
    assert_eq!(
        trip["extras"]["value"],
        json!({"bag": false, "meal": false})
    );
    assert_eq!(trip["with"]["value"], json!(["bo", "ann"]));
    assert_eq!(trip["seat"], first["form trip"]["trip"]["seat"]);
    drop(card);
}

/// A card made again from the state its host kept, or given the state of the same card open
/// somewhere else, shows and sends what was put in the other, without a word to its host.
#[gpui::test]
fn a_card_takes_the_state_its_host_kept(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let (card, cx) = open(cx, &sample("form-inputs"), &host, Some(736.));
    click(cx, "choice:Go");
    click(cx, "chip:Figma");
    let at = cx.debug_bounds("field:t:r.c0/f0.field").unwrap().center();
    cx.simulate_click(at, Modifiers::none());
    cx.simulate_input("https://a.example");
    draw(cx);
    let kept = card.read_with(cx, |c, _| c.store().clone());
    let changes = host.changes.get();
    let want = card.read_with(cx, |c, _| {
        ["site", "topics", "tools", "budget"].map(|f| c.store().field(Some("prefs"), f))
    });
    // Back to how it began, then to what was kept.
    let fresh = gpui_agents::openui::parse(&sample("form-inputs")).unwrap();
    cx.update(|window, cx| card.update(cx, |c, cx| c.set_store(fresh.store(), window, cx)));
    draw(cx);
    cx.update(|window, cx| card.update(cx, |c, cx| c.set_store(kept, window, cx)));
    draw(cx);
    assert_eq!(host.changes.get(), changes, "the host was told of its own");
    let now = card.read_with(cx, |c, _| {
        ["site", "topics", "tools", "budget"].map(|f| c.store().field(Some("prefs"), f))
    });
    assert_eq!(now, want);
    click(cx, "choice:Go");
    assert_eq!(
        card.read_with(cx, |c, _| c.store().field(Some("prefs"), "topics")),
        Some(json!({"rust": true, "go": false})),
        "a click changes what was kept"
    );
    // The field shows the kept text: typing goes on from it.
    cx.simulate_click(at, Modifiers::none());
    key(cx, "end");
    cx.simulate_input("/b");
    draw(cx);
    assert_eq!(
        card.read_with(cx, |c, _| c.store().field(Some("prefs"), "site")),
        Some(json!("https://a.example/b"))
    );
}

#[gpui::test]
fn choices_write_the_store(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let (card, cx) = open(cx, &sample("form-inputs"), &host, Some(736.));
    let field = |card: &Entity<gpui_agents::CardView>, cx: &mut VisualTestContext, name: &str| {
        card.read_with(cx, |c, _| c.store().field(Some("prefs"), name))
    };
    // Chips and option cards start with their defaults in the form, as on the web.
    assert_eq!(field(&card, cx, "tools"), Some(json!(["figma"])));
    assert_eq!(field(&card, cx, "style"), Some(json!("collab")));
    click(cx, "chip:Figma");
    assert_eq!(field(&card, cx, "tools"), Some(json!([])));
    click(cx, "chip:Slack");
    assert_eq!(
        field(&card, cx, "tools"),
        Some(json!([])),
        "a disabled chip can't be chosen"
    );
    click(cx, "choice:Go");
    assert_eq!(
        field(&card, cx, "topics"),
        Some(json!({"rust": true, "go": true}))
    );
    click(cx, "choice:Pro");
    assert_eq!(field(&card, cx, "plan"), Some(json!("pro")));
    click(cx, "option:Deep Focus");
    assert_eq!(field(&card, cx, "style"), Some(json!("focused")));
    // A select bound to a $variable writes the variable.
    click(cx, "select:r.c0/f4");
    click(cx, "pick:Small");
    assert_eq!(
        card.read_with(cx, |c, _| c.store().var("$size")),
        Some(json!("s"))
    );
    click(cx, "choice:Email");
    assert_eq!(
        card.read_with(cx, |c, _| c.store().field(None, "alerts")),
        Some(json!({"email": false, "sms": false}))
    );
}

#[gpui::test]
fn text_fields_and_the_slider_write_the_store_from_the_keyboard_and_the_pointer(
    cx: &mut TestAppContext,
) {
    let host = TestHost::new(Images::Refuse);
    let (card, cx) = open(cx, &sample("form-inputs"), &host, Some(736.));
    let field = |card: &Entity<gpui_agents::CardView>, cx: &mut VisualTestContext, name: &str| {
        card.read_with(cx, |c, _| c.store().field(Some("prefs"), name))
    };
    // A click puts the focus in a field, and Tab moves it through the fields in order.
    let at = cx
        .debug_bounds("field:t:r.c0/f0.field")
        .expect("the website field")
        .center();
    cx.simulate_click(at, Modifiers::none());
    draw(cx);
    cx.simulate_input("https://a.example");
    key(cx, "tab");
    cx.simulate_input("42");
    key(cx, "tab");
    cx.simulate_input("s3cret");
    key(cx, "tab");
    // Enter in a text area is a new line, not a press.
    cx.simulate_input("Hi");
    key(cx, "enter");
    cx.simulate_input("there");
    draw(cx);
    assert_eq!(field(&card, cx, "site"), Some(json!("https://a.example")));
    assert_eq!(field(&card, cx, "age"), Some(json!("42")));
    assert_eq!(field(&card, cx, "code"), Some(json!("s3cret")));
    assert_eq!(field(&card, cx, "notes"), Some(json!("Hi\nthere")));
    assert!(host.sent.borrow().is_empty(), "nothing was sent");

    // The slider: a press on its track moves it there, an arrow key steps it, and a drag
    // follows the pointer to where it's let go.
    let track = cx.debug_bounds("t:slider:r.c0/f6").expect("the slider");
    let (left, right) = (
        point(track.left() + px(1.), track.center().y),
        point(track.right() - px(1.), track.center().y),
    );
    assert_eq!(
        field(&card, cx, "budget"),
        None,
        "untouched, it's its default"
    );
    cx.simulate_click(left, Modifiers::none());
    draw(cx);
    assert_eq!(field(&card, cx, "budget"), Some(json!([0])));
    key(cx, "right");
    assert_eq!(field(&card, cx, "budget"), Some(json!([50])));
    cx.simulate_mouse_down(left, MouseButton::Left, Modifiers::none());
    draw(cx);
    cx.simulate_mouse_move(right, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    cx.simulate_mouse_up(right, MouseButton::Left, Modifiers::none());
    draw(cx);
    assert_eq!(field(&card, cx, "budget"), Some(json!([500])));
}

/// Draws frames as the display would, until nothing more is asked, and says how many there were.
fn run_frames(cx: &mut VisualTestContext) -> usize {
    for frames in 0..200 {
        let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
        if asked == 0 {
            return frames;
        }
        cx.executor().advance_clock(Duration::from_millis(16));
        draw(cx);
    }
    panic!("the frames never stopped");
}

#[gpui::test]
fn tabs_and_sections_switch_with_motion_that_ends(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let (_, cx) = open(cx, &sample("tabs-accordion"), &host, Some(400.));
    assert!(
        !drawn(cx, "field:t:r.c0.s1.0.table"),
        "the second tab's table isn't drawn yet"
    );
    click(cx, "tab:Details");
    assert!(
        cx.debug_bounds("field:t:r.c0.s1.0.table").is_some(),
        "the chosen tab's content is"
    );
    // As react-ui's: the newest section open until someone presses one, then one at a time.
    assert!(!drawn(cx, "open:What is due?"));
    assert!(drawn(cx, "open:What is next?"));
    click(cx, "section:What is due?");
    assert!(drawn(cx, "open:What is due?"));
    assert!(
        !drawn(cx, "open:What is next?"),
        "opening one closed the other"
    );
    // The chevron turns and the content fades in over real frames, then it all stops.
    let frames = run_frames(cx);
    assert!(frames >= 3, "it moved over {frames} frames");
    click(cx, "section:What is due?");
    assert!(!drawn(cx, "open:What is due?"));
    assert!(
        !drawn(cx, "open:What is next?"),
        "pressing the open one closes it"
    );
    run_frames(cx);
    assert_eq!(run_frames(cx), 0);
}

#[gpui::test]
fn a_carousel_slides_one_way_and_back(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let (_, cx) = open(cx, &sample("steps-carousel-separator"), &host, Some(400.));
    assert!(drawn(cx, "r.c2:slide0"));
    click(cx, "r.c2:next");
    assert!(drawn(cx, "r.c2:slide1"));
    assert!(run_frames(cx) >= 3, "the slide moves in");
    click(cx, "r.c2:next");
    click(cx, "r.c2:next");
    assert!(drawn(cx, "r.c2:slide2"), "it stops at the last");
    click(cx, "r.c2:previous");
    assert!(drawn(cx, "r.c2:slide1"));
}

/// A table pages its rows ten at a time, as react-ui's does: Previous and Next at its right
/// with "1 / 3" between, the columns as wide on every page.
#[gpui::test]
fn a_table_shows_ten_rows_to_a_page(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let rows: Vec<String> = (0..25).map(|i| format!("\"row {i}\"")).collect();
    let src = format!(
        "root = Stack([Table([Col(\"Name\", [{}])])])",
        rows.join(", ")
    );
    let (_, cx) = open(cx, &src, &host, Some(400.));
    let shown = |cx: &mut VisualTestContext| -> Vec<usize> {
        (0..25)
            .filter(|r| drawn(cx, &format!("r.c0:row{r}")))
            .collect()
    };
    assert_eq!(shown(cx), (0..10).collect::<Vec<_>>());
    let row = cx.debug_bounds("t:r.c0:row0").unwrap();
    let width = row.size.width;
    click(cx, "r.c0:next");
    assert_eq!(shown(cx), (10..20).collect::<Vec<_>>());
    assert_eq!(cx.debug_bounds("t:r.c0:row10").unwrap().size.width, width);
    click(cx, "r.c0:next");
    assert_eq!(shown(cx), (20..25).collect::<Vec<_>>());
    // The last page: Next does nothing.
    click(cx, "r.c0:next");
    assert_eq!(shown(cx), (20..25).collect::<Vec<_>>());
    click(cx, "r.c0:previous");
    assert_eq!(shown(cx), (10..20).collect::<Vec<_>>());
    // At the table's right (its rows' right, inside its border).
    let next = cx.debug_bounds("t:r.c0:next").unwrap();
    assert!(
        (row.right() - next.right()).abs() < px(3.),
        "{row:?} {next:?}"
    );
}

/// Ten rows or fewer: one page, no pager.
#[gpui::test]
fn a_short_table_has_no_pages(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let rows: Vec<String> = (0..10).map(|i| format!("\"row {i}\"")).collect();
    let src = format!(
        "root = Stack([Table([Col(\"Name\", [{}])])])",
        rows.join(", ")
    );
    let (_, cx) = open(cx, &src, &host, Some(400.));
    assert!(drawn(cx, "r.c0:row9"));
    assert!(!drawn(cx, "r.c0:next"));
}

#[gpui::test]
fn a_modal_opens_checks_and_closes_through_its_variable(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let (card, cx) = open(cx, &sample("modal"), &host, Some(736.));
    assert!(!drawn(cx, "close:Edit note"));
    click(cx, "button:Edit");
    assert!(drawn(cx, "close:Edit note"));
    assert_eq!(
        card.read_with(cx, |c, _| c.store().var("$showEdit")),
        Some(json!(true))
    );
    click(cx, "close:Edit note");
    assert!(!drawn(cx, "close:Edit note"));
    assert_eq!(
        card.read_with(cx, |c, _| c.store().var("$showEdit")),
        Some(json!(false))
    );
    // Escape closes it too.
    click(cx, "button:Edit");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!drawn(cx, "close:Edit note"));
    // Save checks the title first, then sends, closes and shows the toast for three seconds.
    click(cx, "button:Edit");
    click(cx, "button:Save");
    assert!(host.sent.borrow().is_empty());
    assert!(drawn(cx, "error:title"));
    let at = cx
        .debug_bounds("field:t:r.c1.c0/f0.field")
        .expect("the title field")
        .center();
    cx.simulate_click(at, Modifiers::none());
    cx.simulate_input("Groceries");
    draw(cx);
    click(cx, "button:Save");
    assert_eq!(host.sent.borrow().len(), 1);
    assert!(host.sent.borrow()[0].contains("Groceries"));
    assert_eq!(
        card.read_with(cx, |c, _| c.store().var("$saved")),
        Some(json!(true))
    );
    cx.executor().advance_clock(Duration::from_secs(4));
    draw(cx);
    assert_eq!(
        card.read_with(cx, |c, _| c.store().var("$saved")),
        Some(json!(false)),
        "the toast hid itself"
    );
}

#[gpui::test]
fn an_editable_table_saves_its_edits_as_the_web_does(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let (_, cx) = open(cx, &sample("editable-table"), &host, Some(736.));
    click(cx, "cell:0:0");
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("Sam Park");
    cx.simulate_keystrokes("enter");
    draw(cx);
    click(cx, "select:r.c1.e1.1");
    click(cx, "pick:Engineering");
    click(cx, "button:Save Changes");
    let sent = host.sent.borrow().clone();
    assert_eq!(sent.len(), 1, "{sent:?}");
    let s = &sent[0];
    assert!(s.starts_with("Save Changes\n\n```json\n{\n  \"form roster\": {\n    \"roster\": {\n      \"roster\": {\n        \"value\": ["), "{s}");
    assert!(
        s.contains("\"Sam Park\"") && s.contains("\"componentType\": \"EditableTable\""),
        "{s}"
    );
    assert!(s.matches("\"eng\"").count() == 2, "both rows' roles: {s}");
}

#[gpui::test]
fn images_come_only_from_the_host(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Later);
    let (card, cx) = open(cx, &sample("images"), &host, Some(400.));
    let asked = host.asked.borrow().clone();
    // The card asks about every source and loads none itself; the host decides.
    assert!(asked.contains(&"/api/files/content?path=school/supply-demand.png".to_string()));
    assert!(asked.contains(&"https://evil.test/track.png".to_string()));
    assert_eq!(
        asked.iter().collect::<std::collections::HashSet<_>>().len(),
        asked.len(),
        "once per source"
    );
    let draws = host.draws.get();
    let reply = host.pending.borrow_mut().remove(0);
    cx.update(|_, cx| reply.deliver(Some(picture()), cx));
    draw(cx);
    assert!(
        host.draws.get() > draws,
        "an image that arrives draws the card again"
    );
    draw(cx);
    assert_eq!(
        host.asked.borrow().len(),
        asked.len(),
        "and isn't asked for again"
    );
    let _ = card;
}

#[gpui::test]
fn nothing_draws_while_nothing_changes(cx: &mut TestAppContext) {
    for name in [
        "form-contact",
        "charts-2d",
        "tabs-accordion",
        "steps-carousel-separator",
        "content",
    ] {
        let host = TestHost::new(Images::Ready);
        let (_, vcx) = open(cx, &sample(name), &host, Some(400.));
        run_frames(vcx);
        let draws = host.draws.get();
        vcx.executor().advance_clock(Duration::from_secs(10));
        vcx.run_until_parked();
        assert_eq!(
            vcx.update(|window, cx| window.simulate_next_frame(cx)),
            0,
            "{name} asks for no frames"
        );
        assert_eq!(host.draws.get(), draws, "{name} didn't draw again");
    }
}

/// A place's card, as a host app's agent writes one: what the host's detector says is a phone
/// number, an email address or a street address copies, in every component a place or a
/// contact is written with; a value inside a button (a list item or a card with an action)
/// stays that button's.
const PLACE: &str = r#"root = Card([head, details, addr, phone, it, list, table, prose, snips])
head = CardHeader("Blue Bottle Coffee", "1 Ferry Building, San Francisco")
details = EntityList([{left: "Phone", right: "+1 510 555 0100"}, {left: "Email", right: "**hi@example.com**"}], "default")
addr = TextContent("2 Ferry Building, Oakland")
phone = Text("text", "+1 510 555 0101")
it = IconText(Icon("phone"), "neutral", "m", "+1 510 555 0102", "Call ahead", false, "horizontal")
list = ListBlock([ListItem("+1 510 555 0103", "Front desk"), ListItem("+1 510 555 0104", null, null, "Call", @ToAssistant("call"))])
table = Table([Col("Branch", ["Mission"]), Col("Phone", ["+1 510 555 0105"])])
prose = TextContent("Call us on +1 510 555 0106 any day.")
snips = SnippetCardBlock([SnippetCardItem("a", IconText(Icon("phone"), "neutral", "m", "+1 510 555 0107", null, false, "horizontal"))], "grid", true, @ToAssistant("more"))"#;

#[gpui::test]
fn a_value_the_host_marks_copies_on_a_click_and_tells_the_host(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let (card, cx) = open(cx, PLACE, &host, Some(500.));
    let copies = [
        "1 Ferry Building, San Francisco",
        "+1 510 555 0100",
        "hi@example.com",
        "2 Ferry Building, Oakland",
        "+1 510 555 0101",
        "+1 510 555 0102",
        "+1 510 555 0103",
        "+1 510 555 0105",
    ];
    for c in copies {
        assert!(drawn(cx, &format!("copy:{c}")), "{c} copies");
    }
    for not in [
        "Blue Bottle Coffee",
        "Phone",
        "Call ahead",
        "Front desk",
        "Mission",
    ] {
        assert!(
            !drawn(cx, &format!("copy:{not}")),
            "{not} isn't something to copy"
        );
    }
    // A value in a list item or a card with an action is that button's: the host isn't asked.
    for pressed in ["+1 510 555 0104", "+1 510 555 0107"] {
        assert!(!drawn(cx, &format!("copy:{pressed}")), "{pressed}");
        assert!(!host.copy_asked.borrow().contains(pressed), "{pressed}");
    }
    // Markdown is asked about as it reads; prose that only holds a number isn't one.
    let asked = host.copy_asked.borrow().clone();
    assert!(asked.contains("hi@example.com"), "{asked:?}");
    assert!(!asked.iter().any(|a| a.contains('*')), "{asked:?}");
    assert!(
        asked.contains("Call us on +1 510 555 0106 any day."),
        "{asked:?}"
    );

    let events: Rc<RefCell<Vec<CardEvent>>> = Rc::default();
    let e = events.clone();
    let _sub = cx.update(|_, cx| {
        cx.subscribe(&card, move |_, ev: &CardEvent, _| {
            e.borrow_mut().push(ev.clone())
        })
    });
    for c in [
        "+1 510 555 0100",
        "hi@example.com",
        "2 Ferry Building, Oakland",
        "+1 510 555 0105",
    ] {
        click(cx, &format!("copy:{c}"));
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some(c)
        );
    }
    assert_eq!(
        host.copied.borrow().as_slice(),
        [
            "+1 510 555 0100",
            "hi@example.com",
            "2 Ferry Building, Oakland",
            "+1 510 555 0105"
        ]
    );
    assert_eq!(
        events.borrow().as_slice(),
        [
            CardEvent::Copied("+1 510 555 0100".into()),
            CardEvent::Copied("hi@example.com".into()),
            CardEvent::Copied("2 Ferry Building, Oakland".into()),
            CardEvent::Copied("+1 510 555 0105".into()),
        ]
    );
    assert!(host.sent.borrow().is_empty(), "a copy sends nothing");
    assert!(
        host.opened.borrow().is_empty(),
        "an email address GitHub's Markdown made a link of copies, and opens nothing"
    );
    assert_eq!(cx.opened_url(), None, "not even in the mail app");
    assert_eq!(host.changes.get(), 0, "nor changes the card");
}

#[gpui::test]
fn nothing_copies_unless_the_host_says(cx: &mut TestAppContext) {
    struct Plain(Rc<TestHost>);
    impl CardHost for Plain {
        fn theme(&self, cx: &App) -> CardTheme {
            self.0.theme(cx)
        }
        fn send(&self, text: &str, cx: &mut App) {
            self.0.send(text, cx);
        }
        fn open_link(&self, link: &Link, cx: &mut App) {
            self.0.open_link(link, cx);
        }
    }
    let inner = TestHost::new(Images::Refuse);
    let (_, cx) = open_with(cx, PLACE, Rc::new(Plain(inner)), Some(500.));
    assert!(!drawn(cx, "copy:+1 510 555 0100"));
    // The address in a TextContent is text to select, as any is.
    assert_eq!(select_and_copy(cx, "md:r.c2"), "2 Ferry Building, Oakland");
}

/// Drags across the first line of what's marked `what` and copies the selection with the
/// keyboard: what was selected.
fn select_and_copy(cx: &mut VisualTestContext, what: &str) -> String {
    let sel: &'static str = Box::leak(format!("t:{what}").into_boxed_str());
    let b = cx.debug_bounds(sel).expect(what);
    let (from, to) = (
        b.origin + point(px(1.), px(8.)),
        point(b.right() - px(1.), b.origin.y + px(8.)),
    );
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(String::new())));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    draw(cx);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    draw(cx);
    cx.simulate_keystrokes("secondary-c");
    draw(cx);
    cx.read_from_clipboard()
        .and_then(|c| c.text())
        .unwrap_or_default()
}

/// Text that isn't something to copy beside values that are stays text to select, and
/// selecting it copies nothing for the host.
#[gpui::test]
fn prose_beside_copies_stays_selectable(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let (_, cx) = open(cx, PLACE, &host, Some(500.));
    assert_eq!(
        select_and_copy(cx, "md:r.c7"),
        "Call us on +1 510 555 0106 any day."
    );
    assert!(host.copied.borrow().is_empty());
}

/// A copy is a button to assistive technology, labelled with what it copies, and the keyboard
/// reaches it: Tab stops on it, and Enter or Space copies.
#[gpui::test]
fn a_copy_is_a_labelled_button_the_keyboard_reaches(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    gpui_core::audit_start();
    let program = r#"root = Card([CardHeader("Blue Bottle Coffee", "1 Ferry Building, San Francisco"), Text("text", "+1 510 555 0101")])"#;
    let (_, cx) = open(cx, program, &host, Some(500.));
    let audited = gpui_core::audit_take();
    for c in ["1 Ferry Building, San Francisco", "+1 510 555 0101"] {
        let label = format!("Copy {c}");
        assert!(
            audited
                .iter()
                .any(|a| a.role == Role::Button && a.label.as_ref().is_some_and(|l| *l == label)),
            "{label}: {audited:?}"
        );
    }
    cx.update(|window, cx| window.focus_next(cx));
    draw(cx);
    key(cx, "enter");
    key(cx, "tab");
    key(cx, "space");
    assert_eq!(
        host.copied.borrow().as_slice(),
        ["1 Ferry Building, San Francisco", "+1 510 555 0101"]
    );
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("+1 510 555 0101")
    );
}

/// A key pressed and let go (a button acts when the key comes up, as on the web).
fn key(cx: &mut VisualTestContext, key: &'static str) {
    let keystroke = Keystroke::parse(key).unwrap();
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
    draw(cx);
}

#[gpui::test]
fn the_keyboard_reaches_every_button(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let (_, cx) = open(cx, &sample("buttons"), &host, Some(400.));
    // The first stop in the window's tab order is the first button.
    cx.update(|window, cx| window.focus_next(cx));
    draw(cx);
    key(cx, "enter");
    assert_eq!(host.sent.borrow().len(), 1, "Enter presses it");
    assert!(host.sent.borrow()[0].starts_with("Tell me more"));
    key(cx, "tab");
    key(cx, "space");
    assert_eq!(
        host.sent.borrow().len(),
        2,
        "Tab moves to the next and Space presses it"
    );
    assert!(host.sent.borrow()[1].starts_with("Explain the second chart"));
}

#[gpui::test]
fn a_card_that_cant_be_read_says_so(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let (card, cx) = open(cx, "just some prose", &host, Some(400.));
    assert_eq!(
        card.read_with(cx, |c, _| c.error().cloned()),
        Some(gpui_agents::openui::CardError::NoRoot)
    );
    assert!(drawn(cx, "note"), "a note takes its place");
}

#[gpui::test]
fn a_card_too_large_says_so(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let big = format!(
        "root = Stack([TextContent(\"{}\")])",
        "x".repeat(gpui_agents::openui::MAX_SOURCE_BYTES)
    );
    let (card, cx) = open(cx, &big, &host, Some(400.));
    assert_eq!(
        card.read_with(cx, |c, _| c.error().cloned()),
        Some(gpui_agents::openui::CardError::TooLarge)
    );
    assert!(drawn(cx, "note"));
}

#[gpui::test]
fn date_pickers_show_and_write_the_store_s_dates(cx: &mut TestAppContext) {
    let host = TestHost::new(Images::Refuse);
    let program = r#"root = Stack([Form("trip", Buttons([Button("Move", @Set($d, "2026-05-06"), "secondary")]), [FormControl("Day", DatePicker("day", "single", null, $d)), FormControl("Stay", DatePicker("stay", "range", null, $r))])])
$d = "2026-03-04"
$r = {from: "2026-01-10", to: "2026-01-12"}"#;
    let (card, cx) = open(cx, program, &host, Some(400.));
    let var = |card: &Entity<gpui_agents::CardView>, cx: &mut VisualTestContext, name| {
        card.read_with(cx, |c, _| c.store().var(name))
    };
    let open_field = |cx: &mut VisualTestContext, sel: &'static str| {
        let at = cx.debug_bounds(sel).expect("the date field").center();
        cx.simulate_click(at, Modifiers::none());
        draw(cx);
    };
    // The month opens on the stored day: one to the right and Enter picks the next.
    open_field(cx, "field:t:r.c0/f0.date");
    key(cx, "right");
    key(cx, "enter");
    assert_eq!(var(&card, cx, "$d"), Some(json!("2026-03-05")));
    // A press that sets the $variable moves the picker too.
    click(cx, "button:Move");
    open_field(cx, "field:t:r.c0/f0.date");
    key(cx, "right");
    key(cx, "enter");
    assert_eq!(var(&card, cx, "$d"), Some(json!("2026-05-07")));

    // A range: Enter starts a new one on the stored start, and the second pick ends it.
    open_field(cx, "field:t:r.c0/f1.date");
    key(cx, "enter");
    assert_eq!(
        var(&card, cx, "$r"),
        Some(json!({"from": "2026-01-10", "to": null}))
    );
    key(cx, "down");
    key(cx, "enter");
    assert_eq!(
        var(&card, cx, "$r"),
        Some(json!({"from": "2026-01-10", "to": "2026-01-17"}))
    );
    // Escape closes the month without picking.
    open_field(cx, "field:t:r.c0/f1.date");
    assert!(
        cx.debug_bounds("day-2026-01-10").is_some(),
        "the month is open"
    );
    key(cx, "escape");
    assert!(
        cx.debug_bounds("day-2026-01-10").is_none(),
        "Escape closed it"
    );
    assert!(host.sent.borrow().is_empty(), "nothing was sent");
}
