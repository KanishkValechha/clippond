//! The popup without a window: keys, what a screen reader gets, and pictures.

use crate::{
    controls::MARKED,
    field,
    popup::{self, Ask, Backend, Page, Popup},
    system::{AtLogin, Pretend},
    theme::{Theme, WIDTH},
    words::Way,
};
use clipsync_clipboard::{Access, ClipData, ClipId, Clipboard, Event, fake::FakeClipboard};
use clipsync_core::{
    api::{
        self, ClipKind, Command, Delivery, Device, DeviceState, LastClip, Nearby, Notice,
        NoticeKind, PairingAttempt, PairingError, PairingOffer, RefusedBecause, Unreachable, View,
    },
    identity::DeviceId,
    net::PathClass,
};
use gpui::{
    Entity, HeadlessAppContext, KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent,
    MouseUpEvent, TestAppContext, VisualTestContext, WindowHandle, accesskit::Live, point,
    prelude::*, px, size,
};
use serde_json::Value;
use std::{
    any::Any,
    cell::{Cell, RefCell},
    path::Path,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

const LINK: &str = "clipsync://pair?v=1&k=3q2-7wABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhs&\
    s=AAECAwQFBgcICQoLDA0ODw&a=192.168.1.24:48653,vpn:100.64.1.2:48653&e=1798200000";

/// When all of this happens, in milliseconds since 1970.
const NOW: u64 = 1_798_200_000_000;

fn first_run() -> View {
    View {
        me: DeviceId([1; 32]),
        name: "Studio".into(),
        paused: false,
        clipboard: Access::Allowed,
        port: Some(48653),
        network_refused: false,
        devices: vec![],
        last: None,
        pairing: None,
        attempt: None,
        nearby: vec![],
        notices: vec![],
    }
}

fn offering() -> View {
    let pairing = PairingOffer {
        link: LINK.into(),
        code: Some("482913".into()),
        expires_at_ms: NOW + 120_000,
    };
    View {
        pairing: Some(pairing),
        ..first_run()
    }
}

fn near(n: usize, name: &str, platform: &str) -> Nearby {
    Nearby {
        key: format!("{n}"),
        name: name.into(),
        platform: platform.into(),
    }
}

/// With what the engine gives for this state, and nothing it wouldn't.
fn device(n: u8, name: &str, platform: &str, state: DeviceState) -> Device {
    let why = (state == DeviceState::NotReachable).then_some(Unreachable::NoAnswer);
    let linked = matches!(state, DeviceState::Connected | DeviceState::Checking);
    Device {
        id: DeviceId([n; 32]),
        name: name.into(),
        platform: platform.into(),
        state,
        reason: api::reason(state, why, name),
        why,
        path: linked.then_some(PathClass::Lan),
        rtt_us: linked.then_some(2400),
        last_contact_ms: Some(NOW - 7 * 60_000),
        paused: false,
        has_older_clip: false,
        introduced_by: None,
        introduced: vec![],
    }
}

fn unreachable(n: u8, name: &str, why: Unreachable) -> Device {
    let state = DeviceState::NotReachable;
    Device {
        reason: api::reason(state, Some(why), name),
        why: Some(why),
        ..device(n, name, "Linux", state)
    }
}

/// Every paired device has its place in the deliveries, also one that is away.
fn copied(deliveries: Vec<(u8, Delivery)>) -> Option<LastClip> {
    let deliveries = deliveries.into_iter();
    Some(LastClip {
        id: ClipId([7; 16]),
        kind: ClipKind::Text,
        size: 42,
        dimensions: None,
        from: None,
        at_ms: NOW,
        deliveries: deliveries.map(|(n, d)| (DeviceId([n; 32]), d)).collect(),
        preview: Some("Meet at the north entrance at 18:30".into()),
    })
}

fn connected() -> View {
    let mut phone = device(2, "Phone", "Android", DeviceState::Connected);
    phone.introduced = vec![DeviceId([4; 32])];
    let mut asleep = device(4, "MacBook Air", "macOS", DeviceState::Asleep);
    asleep.last_contact_ms = Some(NOW - 3 * 3_600_000);
    asleep.introduced_by = Some(DeviceId([2; 32]));
    View {
        devices: vec![
            phone,
            device(3, "Workshop", "Linux", DeviceState::Reconnecting),
            asleep,
        ],
        last: copied(vec![
            (2, Delivery::OnClipboard),
            (3, Delivery::Waiting),
            (4, Delivery::Waiting),
        ]),
        ..first_run()
    }
}

/// All five, and every way in which one can't be reached.
fn all_states() -> View {
    let mut paused = device(3, "Tablet", "Android", DeviceState::Connected);
    (paused.paused, paused.path) = (true, Some(PathClass::Vpn));
    View {
        devices: vec![
            device(2, "Phone", "Android", DeviceState::Connected),
            paused,
            device(4, "Studio display", "macOS", DeviceState::Checking),
            device(5, "Workshop", "Linux", DeviceState::Reconnecting),
            device(6, "MacBook Air", "macOS", DeviceState::Asleep),
            unreachable(7, "Server", Unreachable::NoAnswer),
            unreachable(8, "Kitchen", Unreachable::NotRunning),
            unreachable(9, "Office", Unreachable::Closed),
            unreachable(10, "Old laptop", Unreachable::NotTrusted),
        ],
        last: copied(
            [(2, Delivery::OnClipboard)]
                .into_iter()
                .chain([(
                    3,
                    Delivery::Refused {
                        reason: RefusedBecause::Paused,
                    },
                )])
                .chain([(4, Delivery::Sending { sent: 3, total: 10 })])
                .chain((5..11).map(|n| {
                    (
                        n,
                        Delivery::Refused {
                            reason: RefusedBecause::TooOld,
                        },
                    )
                }))
                .collect(),
        ),
        ..first_run()
    }
}

fn not_saved(id: u64) -> Notice {
    Notice {
        id,
        at_ms: 0,
        kind: NoticeKind::NotSaved,
        others: 0,
    }
}

/// An engine that only remembers what it was asked.
#[derive(Clone, Default)]
struct Remember {
    asked: Rc<RefCell<Vec<Command>>>,
    holds: Rc<Cell<i32>>,
    held: Rc<Cell<i32>>,
}

struct Hold(Rc<Cell<i32>>);
impl Drop for Hold {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

impl Backend for Remember {
    fn send(&self, command: Command) {
        self.asked.borrow_mut().push(command);
    }
    fn hold_pairing(&self) -> Box<dyn Any> {
        self.holds.set(self.holds.get() + 1);
        self.held.set(self.held.get() + 1);
        Box::new(Hold(self.holds.clone()))
    }
}

struct Bench<'a> {
    popup: Entity<Popup>,
    engine: Remember,
    said: Rc<RefCell<Vec<Ask>>>,
    clipboard: FakeClipboard,
    system: Rc<Pretend>,
    now: Rc<Cell<u64>>,
    cx: &'a mut VisualTestContext,
}

/// The popup, open, with a screen reader attached.
fn bench(cx: &mut TestAppContext, view: View) -> Bench<'_> {
    let engine = Remember::default();
    let said = Rc::<RefCell<Vec<Ask>>>::default();
    let clipboard = FakeClipboard::new();
    let system = Rc::new(Pretend::new(Some(clipboard.clone())));
    let now = Rc::new(Cell::new(NOW));
    cx.update(|cx| {
        cx.bind_keys(popup::keys());
        cx.bind_keys(field::keys());
        cx.set_global(Theme::standard(false));
    });
    let clock = now.clone();
    let (popup, cx) =
        cx.add_window_view(move |window, cx| Popup::new(Rc::new(move || clock.get()), window, cx));
    let heard = said.clone();
    cx.update(|_, cx| {
        cx.subscribe(&popup, move |_, a: &Ask, _| heard.borrow_mut().push(*a))
            .detach()
    });
    let (backend, by_hand) = (Rc::new(engine.clone()), Arc::new(clipboard.clone()));
    let mac = system.clone();
    popup.update_in(cx, |p, window, cx| {
        window.activate_window();
        p.started(backend, by_hand, mac, Arc::new(view), cx);
        p.set_shown(true, window, cx);
    });
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    Bench {
        popup,
        engine,
        said,
        clipboard,
        system,
        now,
        cx,
    }
}

/// One thing a screen reader can stop at.
#[derive(Debug, Clone, Default, PartialEq)]
struct Node {
    id: String,
    role: String,
    label: String,
    value: String,
    does: Vec<String>,
    focused: bool,
    /// Read out when it changes.
    live: bool,
    on: Option<bool>,
}

/// Without the marks around names, which nobody sees or hears.
fn plain(text: &str) -> String {
    text.replace(['\u{200e}', '\u{2068}', '\u{2069}'], "")
}

/// Most IDs are names, and read better without the wrapping.
fn name_of(id: &str) -> String {
    let id = id.strip_prefix("Name(\"").unwrap_or(id);
    id.trim_end_matches("\")").into()
}

fn walk(tree: &Value, key: &str, all: &mut Vec<Node>) {
    let node = &tree["nodes"][key];
    let text = |v: &Value| plain(v.as_str().unwrap_or_default());
    let aria = &node["aria"];
    let id = text(&node["element_id"]);
    all.push(Node {
        id: name_of(&id),
        role: text(&aria["role"]),
        label: text(&aria["label"]),
        value: text(&aria["value"]),
        does: aria["on_action"]
            .as_array()
            .into_iter()
            .flatten()
            .map(text)
            .collect(),
        focused: tree["gpui_focus"] == *key,
        live: false,
        on: aria["toggled"].as_str().map(|t| t == "True"),
    });
    for child in node["children"].as_array().into_iter().flatten() {
        walk(tree, child.as_str().unwrap(), all);
    }
}

impl Bench<'_> {
    fn nodes(&mut self) -> Vec<Node> {
        self.cx.run_until_parked();
        let json = self
            .cx
            .update(|window, _| window.debug_a11y_tree_json())
            .unwrap();
        let tree: Value = serde_json::from_str(&json).unwrap();
        let mut all = Vec::new();
        walk(&tree, tree["root"].as_str().unwrap(), &mut all);
        MARKED.with_borrow(|marked| {
            for n in &mut all {
                let mark = marked
                    .iter()
                    .rfind(|(id, _)| name_of(&format!("{id:?}")) == n.id);
                n.live = mark.is_some_and(|(_, m)| *m == Some(Live::Polite));
            }
        });
        all
    }
    fn node(&mut self, id: &str) -> Option<Node> {
        self.nodes().into_iter().find(|n| n.id == id)
    }
    fn focused(&mut self) -> String {
        self.nodes()
            .into_iter()
            .find(|n| n.focused)
            .map(|n| n.id)
            .unwrap_or_default()
    }
    fn view(&mut self, view: View) {
        self.popup.update_in(self.cx, |p, window, cx| {
            p.set_view(Arc::new(view), window, cx)
        });
        self.cx.run_until_parked();
    }
    fn go(&mut self, page: Page) {
        self.popup
            .update_in(self.cx, |p, window, cx| p.go(page, window, cx));
        self.cx.run_until_parked();
    }
    fn show(&mut self, shown: bool) {
        self.popup
            .update_in(self.cx, |p, window, cx| p.set_shown(shown, window, cx));
        self.cx.run_until_parked();
    }
    /// What the node says, or what is there if there is none.
    fn says(&mut self, id: &str) -> String {
        let all = self.nodes();
        match all.iter().find(|n| n.id == id) {
            Some(n) if n.value.is_empty() => n.label.clone(),
            Some(n) => n.value.clone(),
            None => panic!(
                "no {id} in {:?}",
                all.iter().map(|n| &n.id).collect::<Vec<_>>()
            ),
        }
    }
    /// Buttons that belong to one visit of a page have its number in their ID.
    fn tab_to_new(&mut self, name: &str) {
        let start = format!("NamedInteger(\"{name}\", ");
        let id = self.nodes().into_iter().find(|n| n.id.starts_with(&start));
        let id = id.unwrap_or_else(|| panic!("no {name}")).id;
        self.tab_to(&id);
    }
    /// The page with a link can't be used in its first second.
    fn read_it(&mut self) {
        self.cx
            .executor()
            .advance_clock(Duration::from_millis(1001));
        self.cx.run_until_parked();
    }
    fn arrives(&mut self, device: u8, way: Way) {
        self.popup.update_in(self.cx, |p, _, cx| {
            p.arrived(DeviceId([device; 32]), way, cx);
        });
        self.cx.run_until_parked();
    }
    fn lands(&mut self, device: u8) {
        self.popup.update_in(self.cx, |p, _, cx| {
            p.landing(DeviceId([device; 32]), cx);
        });
        self.cx.run_until_parked();
    }
    fn opens(&mut self, link: &str) -> bool {
        let asks = self
            .popup
            .update_in(self.cx, |p, w, cx| p.opened_link(link.into(), w, cx));
        self.cx.run_until_parked();
        asks
    }
    fn tab_to(&mut self, id: &str) {
        for _ in 0..30 {
            if self.focused() == id {
                return;
            }
            self.keys("tab");
        }
        panic!("Tab never gets to {id}");
    }
    /// Whatever just happened, the keyboard goes on from somewhere.
    fn keyboard_lives(&mut self) {
        let at = self.focused();
        assert!(!at.is_empty() && at != "root", "nothing has the focus");
        self.said.take();
        self.keys("escape");
        assert_eq!(self.said.take(), [Ask::Close], "with the focus on {at}");
        self.keys("tab");
        assert_ne!(self.focused(), at, "Tab doesn't move");
        self.keys("cmd-,");
        assert_eq!(self.says("title"), "Settings");
    }
    /// Down and up again. GPUI's own helper leaves out the second, and buttons
    /// wait for it.
    fn keys(&mut self, keys: &'static str) {
        for key in keys.split(' ') {
            self.cx.simulate_keystrokes(key);
            let keystroke = Keystroke::parse(key).unwrap();
            self.cx.simulate_event(KeyUpEvent { keystroke });
        }
    }
    /// What the engine was asked since the last time.
    fn asked(&self) -> Vec<Command> {
        self.engine.asked.take()
    }
    /// Tab from the top until it comes around.
    fn tab_order(&mut self) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        loop {
            self.keys("tab");
            let now = self.focused();
            if all.contains(&now) {
                return all;
            }
            all.push(now);
        }
    }
}

#[gpui::test]
fn the_first_run_reads_in_order(cx: &mut TestAppContext) {
    let mut b = bench(
        cx,
        View {
            nearby: vec![near(1, "Workshop", "Linux")],
            ..offering()
        },
    );
    let nodes = b.nodes();
    let ids: Vec<_> = nodes.iter().map(|n| n.id.as_str()).skip(1).collect();
    assert_eq!(
        ids,
        [
            "popup",
            "title",
            "settings",
            "qr",
            "scan",
            "code-caption",
            "code-shown",
            "address",
            "copy",
            "nearby-title",
            "nearby",
            "nearby-1",
            "enter",
        ]
    );
    let find = |id: &str| nodes.iter().find(|n| n.id == id).unwrap();
    // Digit by digit, or it would be read as a large number.
    assert_eq!(find("code-shown").value, "4 8 2, 9 1 3");
    assert!(find("qr").role == "Image" && find("qr").label.contains("4 8 2, 9 1 3"));
    // The one on this network, and not the VPN's.
    assert_eq!(find("address").value, "This Mac: 192.168.1.24:48653");
    for n in nodes.iter().skip(1) {
        assert!(!n.id.is_empty() && !n.label.is_empty(), "{n:?}");
        assert!(
            n.role != "Button" || n.does.contains(&"Click".into()),
            "{n:?}"
        );
    }
}

#[gpui::test]
fn pairing_is_offered_only_while_it_can_be_seen(cx: &mut TestAppContext) {
    let mut b = bench(cx, first_run());
    assert_eq!(b.engine.holds.get(), 1);
    assert_eq!(b.asked(), [Command::Probe]);
    b.popup.update(b.cx, |p, _| assert!(p.incomplete()));
    b.view(offering());
    b.popup.update(b.cx, |p, _| assert!(!p.incomplete()));
    b.show(false);
    assert_eq!(b.engine.holds.get(), 0);
    b.show(true);
    assert_eq!(b.engine.holds.get(), 1);
    b.keys("cmd-,");
    assert_eq!(
        (b.engine.holds.get(), b.says("title")),
        (0, "Settings".into())
    );
    // Paired from the other side, which leaves nothing to offer.
    b.go(Page::Home);
    assert_eq!(b.engine.holds.get(), 1);
    b.view(connected());
    assert_eq!(b.engine.holds.get(), 0);
    b.tab_to("done");
    b.keys("enter");
    assert!(b.node("devices").is_some() && b.node("qr").is_none());
}

#[gpui::test]
fn opens_where_most_people_want_to_be(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    for page in [Page::Pair, Page::Settings] {
        b.go(page);
        b.show(false);
        assert_eq!(b.engine.holds.get(), 0);
        b.show(true);
        assert_eq!(
            (b.engine.holds.get(), b.says("title")),
            (0, "Clip Sync".into())
        );
    }
    // Whoever looks up the code finds the rest as it was, and types on.
    b.go(Page::Join(None));
    b.cx.simulate_input("192.168.1.9");
    b.show(false);
    b.show(true);
    b.cx.simulate_input(":1");
    assert_eq!(b.says("link"), "192.168.1.9:1");
    // Even if something else had the focus.
    b.keys("shift-tab");
    b.show(false);
    b.show(true);
    assert_eq!(b.focused(), "link");
}

#[gpui::test]
fn every_control_is_a_tab_away(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    assert_eq!(b.focused(), "popup");
    assert_eq!(b.tab_order(), ["settings", "copy", "enter"]);
    b.keys("shift-tab");
    assert_eq!(b.focused(), "enter");
    b.keys("space");
    assert_eq!(b.says("title"), "Pair from this Mac");
    // Straight into the field, and then on from there.
    assert_eq!(b.focused(), "link");
    assert_eq!(b.tab_order(), ["code", "pair", "back", "settings", "link"]);

    b.view(View {
        notices: vec![not_saved(9)],
        ..connected()
    });
    b.go(Page::Home);
    let phone = DeviceId([2; 32]).to_text();
    let dismiss = "NamedInteger(\"dismiss\", 9)";
    assert_eq!(b.tab_order(), ["settings", dismiss, &phone, "add", "sync"]);
    b.asked();
    b.tab_to(dismiss);
    b.keys("enter");
    assert_eq!(b.asked(), [Command::DismissNotice { id: 9 }]);
    b.tab_to("sync");
    b.keys("space");
    assert_eq!(b.asked(), [Command::SetPaused { paused: true }]);
}

#[gpui::test]
fn devices_work_by_keyboard(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let id = |n: u8| DeviceId([n; 32]).to_text();
    let detail = |n: u8| format!("{}-detail", id(n));
    b.tab_to(&id(2));
    // Neither end leads out of the list.
    b.keys("up");
    assert_eq!(b.focused(), id(2));
    b.keys("down down down");
    assert_eq!(b.focused(), id(4));
    assert!(b.node(&detail(4)).is_none());
    b.keys("enter");
    // The parts that don't fit into one line.
    let more = b.node(&detail(4)).unwrap();
    assert!(more.live);
    assert_eq!(more.value, "macOS. Added by Phone.");
    b.keys("space");
    assert!(b.node(&detail(4)).is_none());
    // Tab goes on from the list, and comes back to the same row.
    b.keys("tab");
    assert_eq!(b.focused(), "add");
    b.keys("shift-tab");
    assert_eq!(b.focused(), id(4));
    b.keys("up space");
    assert_eq!((b.focused(), b.node(&detail(3)).is_some()), (id(3), true));
    // Another order of the same devices.
    let mut turned = connected();
    turned.devices.reverse();
    b.view(turned);
    assert_eq!((b.focused(), b.node(&detail(3)).is_some()), (id(3), true));
    // That one is removed elsewhere.
    let mut fewer = connected();
    fewer.devices.retain(|d| d.name != "Workshop");
    b.view(fewer);
    b.keyboard_lives();
}

#[gpui::test]
fn escape_closes_and_the_usual_shortcuts_work(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    b.keys("escape");
    b.keys("cmd-w");
    b.keys("cmd-q");
    assert_eq!(b.said.take(), [Ask::Close, Ask::Close, Ask::Quit]);
    b.keys("cmd-,");
    assert_eq!(b.says("title"), "Settings");
    // From inside a field too.
    b.go(Page::Join(None));
    b.keys("escape");
    assert_eq!(b.said.take(), [Ask::Close]);
}

/// The six cases in which the control with the focus goes away.
mod the_keyboard_goes_on {
    use super::*;

    fn paired() -> View {
        let attempt = Some(PairingAttempt::Paired {
            device: DeviceId([2; 32]),
            name: "Phone".into(),
        });
        View {
            attempt,
            ..connected()
        }
    }

    #[gpui::test]
    fn after_pairing_from_the_code_field(cx: &mut TestAppContext) {
        let mut b = bench(cx, offering());
        b.go(Page::Join(None));
        b.cx.simulate_input("192.168.1.9:48653");
        b.keys("tab");
        b.cx.simulate_input("123456");
        b.keys("enter");
        assert_eq!(b.focused(), "code");
        b.view(paired());
        assert_eq!(b.says("title"), "Paired with Phone");
        b.keyboard_lives();
    }

    #[gpui::test]
    fn when_the_other_side_pairs(cx: &mut TestAppContext) {
        let mut b = bench(cx, offering());
        b.tab_to("enter");
        b.view(connected());
        assert_eq!(b.says("title"), "Paired with Phone");
        b.keyboard_lives();
    }

    #[gpui::test]
    fn when_pair_turns_into_connecting(cx: &mut TestAppContext) {
        let mut b = bench(cx, offering());
        b.go(Page::Join(None));
        b.tab_to("pair");
        let attempt = Some(PairingAttempt::Connecting);
        b.view(View {
            attempt,
            ..offering()
        });
        // Return again would otherwise take back what it has just started.
        assert_eq!(b.focused(), "popup");
        b.asked();
        b.keys("enter space");
        assert_eq!(b.asked(), []);
        b.tab_to("cancel");
        b.keys("enter");
        assert_eq!(b.asked(), [Command::CancelPairing]);
        b.view(offering());
        assert_eq!(b.focused(), "popup");
        b.keyboard_lives();
    }

    #[gpui::test]
    fn after_a_notice_is_dismissed(cx: &mut TestAppContext) {
        let mut b = bench(cx, connected());
        let notices = |ids: &[u64]| View {
            notices: ids.iter().map(|id| not_saved(*id)).collect(),
            ..connected()
        };
        b.view(notices(&[8, 9]));
        b.tab_to("NamedInteger(\"dismiss\", 8)");
        b.view(notices(&[9]));
        assert_eq!(b.focused(), "NamedInteger(\"dismiss\", 9)");
        b.view(notices(&[]));
        assert_eq!(b.focused(), "popup");
        b.keyboard_lives();
    }

    #[gpui::test]
    fn after_a_new_code_is_asked_for(cx: &mut TestAppContext) {
        let mut spent = offering();
        spent.pairing.as_mut().unwrap().code = None;
        let mut b = bench(cx, spent);
        assert!(b.node("code-shown").is_none() && b.node("code-spent").unwrap().live);
        b.tab_to("new-code");
        b.keys("enter");
        assert_eq!((b.engine.holds.get(), b.engine.held.get()), (1, 2));
        b.view(offering());
        assert!(b.node("new-code").is_none());
        b.keyboard_lives();
    }

    #[gpui::test]
    fn when_a_link_hides_the_code_field(cx: &mut TestAppContext) {
        let mut b = bench(cx, offering());
        b.clipboard.user_copy(ClipData::text(LINK));
        b.go(Page::Join(None));
        // The paste arrives when the focus has moved on already.
        b.cx.simulate_keystrokes("cmd-v tab");
        assert!(b.node("code").is_none());
        assert_eq!(b.focused(), "popup");
        b.keyboard_lives();
    }
}

#[gpui::test]
fn pairs_by_link(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    b.tab_to("enter");
    b.keys("enter");
    b.asked();
    b.keys("enter");
    assert_eq!(b.says("wrong"), "Enter a link or an address first.");
    b.clipboard.user_copy(ClipData::text(format!("{LINK}\n")));
    b.keys("cmd-v");
    // A link has everything in it.
    assert!(b.node("wrong").is_none() && b.node("code").is_none());
    b.keys("enter");
    assert_eq!(b.asked(), [Command::PairWithLink { link: LINK.into() }]);

    b.view(View {
        attempt: Some(PairingAttempt::Connecting),
        ..first_run()
    });
    assert_eq!(b.says("connecting"), "Connecting…");
    assert_eq!(b.focused(), "link");
    b.view(View {
        attempt: Some(PairingAttempt::Failed {
            why: PairingError::Expired,
        }),
        ..first_run()
    });
    assert!(b.says("wrong").contains("expired"));

    let device = DeviceId([2; 32]);
    let attempt = Some(PairingAttempt::Paired {
        device,
        name: "Phone".into(),
    });
    b.view(View {
        attempt,
        ..connected()
    });
    assert_eq!(b.asked(), [Command::CancelPairing]);
    assert_eq!(b.says("title"), "Paired with Phone");
    b.go(Page::Home);
    assert_eq!(b.says("summary"), "Connected to Phone");
}

#[gpui::test]
fn pairs_by_code(cx: &mut TestAppContext) {
    let mut b = bench(
        cx,
        View {
            nearby: vec![near(1, "Workshop", "Linux")],
            ..offering()
        },
    );
    b.tab_to("nearby-1");
    b.keys("enter");
    assert_eq!(b.focused(), "code");
    assert!(b.node("link").is_none());
    b.asked();
    b.cx.simulate_input("12 34");
    b.keys("enter");
    assert!(b.says("wrong").contains("six digits"));
    assert!(b.asked().is_empty());
    b.cx.simulate_input("5-6");
    assert!(b.node("wrong").is_none());
    b.keys("tab enter");
    let code = "123456".to_string();
    assert_eq!(
        b.asked(),
        [Command::PairWithCode {
            target: "1".into(),
            code: code.clone()
        }]
    );
    // The same with an address typed by hand.
    b.go(Page::Join(None));
    b.cx.simulate_input("192.168.1.9:48653");
    b.keys("enter");
    let target = "192.168.1.9:48653".to_string();
    assert_eq!(b.asked(), [Command::PairWithCode { target, code }]);
}

#[gpui::test]
fn the_link_can_be_sent_by_hand(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    let seen = Arc::<Mutex<Vec<bool>>>::default();
    let sink = seen.clone();
    b.clipboard.subscribe(Box::new(move |e| {
        if let Event::Changed(s) = e {
            sink.lock().unwrap().push(s.flags.concealed);
        }
    }));
    b.asked();
    b.tab_to("copy");
    b.keys("enter");
    // A fresh one, since this one may be about to expire.
    assert_eq!(b.asked(), [Command::StartPairing]);
    assert!(seen.lock().unwrap().is_empty());
    let fresh = LINK.replace("AAEC", "BBBB");
    let mut view = offering();
    view.pairing.as_mut().unwrap().link = fresh.clone();
    b.view(view.clone());
    assert_eq!(b.clipboard.contents().as_text(), Some(&*fresh));
    // The mark that keeps it from other devices.
    assert_eq!(*seen.lock().unwrap(), [true]);
    let said = b.node("copied").unwrap();
    assert!(
        said.live && said.value.starts_with("Link copied."),
        "{said:?}"
    );
    // Whoever sends it leaves the popup, and it has to be good until it expires.
    b.show(false);
    assert_eq!(b.engine.holds.get(), 1);
    b.now.set(NOW + 119_000);
    b.cx.executor().advance_clock(Duration::from_secs(119));
    b.cx.run_until_parked();
    assert_eq!(b.engine.holds.get(), 1);
    b.now.set(NOW + 121_000);
    b.cx.executor().advance_clock(Duration::from_secs(5));
    b.cx.run_until_parked();
    assert_eq!(b.engine.holds.get(), 0);

    // Once a device came, nothing more is offered.
    b.show(true);
    b.tab_to("copy");
    b.keys("enter");
    b.view(offering());
    b.show(false);
    assert_eq!(b.engine.holds.get(), 1);
    b.view(connected());
    assert_eq!(b.engine.holds.get(), 0);
}

#[gpui::test]
fn typing_in_a_field(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    b.go(Page::Join(None));
    b.cx.simulate_input("one two");
    b.keys("alt-backspace");
    assert_eq!(b.says("link"), "one ");
    b.keys("cmd-left delete right shift-right backspace");
    b.cx.simulate_input("é");
    assert_eq!(b.says("link"), "né ");
    b.keys("cmd-a");
    b.cx.simulate_input("x");
    assert_eq!(b.says("link"), "x");
    b.keys("cmd-v");
    assert_eq!(b.says("link"), "x");
    assert_eq!(b.says("wrong"), "There is no text to paste.");
    b.clipboard.set_access(Access::Denied);
    b.keys("cmd-v");
    assert!(
        b.says("wrong")
            .starts_with("macOS doesn't let Clip Sync paste.")
    );
}

#[gpui::test]
fn editing_as_everywhere_on_the_mac(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    b.go(Page::Join(None));
    b.cx.simulate_input("one two three");
    // What was typed in one go is undone in one go.
    b.keys("cmd-z");
    assert_eq!(b.node("link").unwrap().value, "");
    b.keys("cmd-shift-z");
    assert_eq!(b.says("link"), "one two three");
    b.keys("alt-shift-left cmd-c");
    assert_eq!(b.clipboard.contents().as_text(), Some("three"));
    b.keys("alt-left alt-shift-left cmd-x");
    assert_eq!(b.clipboard.contents().as_text(), Some("one "));
    assert_eq!(b.says("link"), "two three");
    b.keys("ctrl-e cmd-v");
    assert_eq!(b.says("link"), "two threeone ");
    b.keys("cmd-z cmd-z");
    assert_eq!(b.says("link"), "one two three");
    b.keys("ctrl-a alt-shift-right backspace");
    assert_eq!(b.says("link"), " two three");
    b.keys("alt-right ctrl-k");
    assert_eq!(b.says("link"), " two");
    b.keys("cmd-backspace");
    assert_eq!(b.node("link").unwrap().value, "");
    // Nothing brings back a code once it is used.
    b.view(View {
        attempt: Some(PairingAttempt::Paired {
            device: DeviceId([2; 32]),
            name: "Phone".into(),
        }),
        ..connected()
    });
    b.go(Page::Join(None));
    b.keys("cmd-z");
    assert_eq!(b.node("link").unwrap().value, "");
}

#[gpui::test]
fn two_clicks_take_a_word_and_three_take_all(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    b.go(Page::Join(None));
    b.cx.simulate_input("one two three");
    let place = b.popup.update(b.cx, |p, _| p.focused_place().unwrap());
    // On the first word.
    let position = point(place.left() + px(16.), place.center().y);
    for (click_count, taken) in [(2, "one"), (3, "one two three")] {
        let (button, modifiers) = (MouseButton::Left, Modifiers::default());
        b.cx.simulate_event(MouseDownEvent {
            button,
            position,
            modifiers,
            click_count,
            first_mouse: false,
        });
        b.cx.simulate_event(MouseUpEvent {
            button,
            position,
            modifiers,
            click_count,
        });
        b.keys("cmd-c");
        assert_eq!(b.clipboard.contents().as_text(), Some(taken));
    }
}

#[gpui::test]
fn a_reader_hears_the_state_of_every_device(cx: &mut TestAppContext) {
    let mut b = bench(cx, all_states());
    let said: Vec<_> = b.nodes().into_iter().map(|n| n.label).collect();
    for row in [
        "Phone, Connected. Android · this network",
        "Tablet, Connected. Android · VPN · paused there",
        "Studio display, Checking. macOS · this network",
        "Workshop, Reconnecting. Last answered 7 minutes ago",
        "MacBook Air, Asleep. Last answered 7 minutes ago",
        "Server, Not reachable. Last answered 7 minutes ago",
        "Kitchen, Not reachable. Clip Sync isn't running there",
        "Office, Not reachable. Closed on that device",
        "Old laptop, Not reachable. No longer trusts this Mac",
    ] {
        assert!(said.iter().any(|s| s == row), "{row} is not in {said:#?}");
    }
}

#[gpui::test]
fn a_reader_hears_what_changes(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let sync = b.node("sync").unwrap();
    assert_eq!((sync.role.as_str(), sync.on), ("Switch", Some(true)));
    for id in ["summary", "last-status"] {
        assert!(b.node(id).unwrap().live, "{id}");
    }
    assert_eq!(b.says("summary"), "Connected to Phone");
    assert_eq!(
        b.says("last-status"),
        "Text · Received by Phone · 2 waiting"
    );

    let mut view = connected();
    view.paused = true;
    view.notices = vec![not_saved(3)];
    view.clipboard = Access::Denied;
    view.port = None;
    view.last = copied(vec![(2, Delivery::Sending { sent: 1, total: 3 })]);
    b.view(view);
    assert_eq!(b.says("summary"), "Paused. Nothing is sent or received.");
    assert_eq!(b.node("sync").unwrap().on, Some(false));
    // Not every percent.
    assert_eq!(b.says("last-status"), "Text · Sending to Phone");
    for id in ["no-access", "no-port", "NamedInteger(\"notice\", 3)"] {
        assert!(b.node(id).unwrap().live, "{id}");
    }
    assert!(b.says("no-access").contains("System Settings"));
    // The icon says as much to someone who never opens the popup.
    let (dimmed, help) = b.popup.update(b.cx, |p, _| p.status());
    assert!(dimmed && help.starts_with("Paused."), "{help}");
    assert!(help.contains("doesn't let Clip Sync read"), "{help}");
}

#[gpui::test]
fn says_why_it_cannot_start(cx: &mut TestAppContext) {
    let mut b = bench(cx, first_run());
    let why = "Another Clip Sync is running and doesn't answer.";
    b.popup.update(b.cx, |p, cx| p.failed(why.into(), cx));
    let note = b.node("failed").unwrap();
    assert!(note.live && note.value.contains(why), "{note:?}");
    let (_, help) = b.popup.update(b.cx, |p, _| p.status());
    assert_eq!(help, format!("Clip Sync can't start. {why}"));
    b.tab_to("quit");
    b.keys("enter");
    assert_eq!(b.said.take(), [Ask::Quit]);
}

#[gpui::test]
fn time_goes_on_while_it_is_open(cx: &mut TestAppContext) {
    let mut view = connected();
    view.devices[1].last_contact_ms = Some(NOW - 5000);
    let row = DeviceId([3; 32]).to_text();
    let mut b = bench(cx, view);
    assert!(b.says(&row).ends_with("Last answered just now"));
    b.now.set(NOW + 65_000);
    b.cx.executor().advance_clock(Duration::from_secs(21));
    assert!(b.says(&row).ends_with("Last answered 1 minute ago"));
}

#[gpui::test]
fn nothing_copied_can_be_found_once_it_is_closed(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    assert_eq!(b.says("last-text"), "Meet at the north entrance at 18:30");
    b.show(false);
    assert!(b.node("last-text").is_none());
}

#[gpui::test]
fn fits_on_the_screen(cx: &mut TestAppContext) {
    let many = View {
        nearby: (0..8)
            .map(|n| near(n, &format!("Computer {n}"), "Linux"))
            .collect(),
        ..offering()
    };
    let mut b = bench(cx, many.clone());
    let height = |b: &mut Bench| {
        b.nodes();
        b.popup.update(b.cx, |p, _| p.height())
    };
    let eight = height(&mut b);
    b.view(View {
        nearby: many.nearby[..5].to_vec(),
        ..many.clone()
    });
    assert_eq!(height(&mut b), eight, "a long list scrolls");
    b.view(View {
        nearby: many.nearby[..4].to_vec(),
        ..many.clone()
    });
    assert!(height(&mut b) < eight);

    // A small screen, with as much to say as there can be.
    b.view(many);
    let room = px(420.);
    b.popup.update(b.cx, |p, _| p.set_room(room));
    b.cx.simulate_resize(size(WIDTH, room));
    let every_control_shows = |b: &mut Bench| {
        assert_eq!(height(b), room);
        for id in b.tab_order() {
            b.tab_to(&id);
            b.cx.run_until_parked();
            let place = b.popup.update(b.cx, |p, _| p.focused_place()).unwrap();
            let inside = place.top() >= px(0.) && place.bottom() <= room;
            assert!(inside, "{id} is at {place:?}");
            // Nor behind the title or the bottom.
            let middle = b.popup.update(b.cx, |p, _| p.middle_place());
            let fixed = place.bottom() <= middle.top() || place.top() >= middle.bottom();
            let within = place.top() >= middle.top() && place.bottom() <= middle.bottom();
            assert!(
                fixed || within,
                "{id} is at {place:?}, the middle at {middle:?}"
            );
        }
    };
    every_control_shows(&mut b);
    b.view(View {
        notices: (0..6).map(not_saved).collect(),
        clipboard: Access::Denied,
        port: None,
        ..all_states()
    });
    b.go(Page::Home);
    every_control_shows(&mut b);
    // The last row too, with what it opens to.
    b.tab_to(&DeviceId([2; 32]).to_text());
    b.keys("down down down down down down down down enter");
    b.nodes();
    let place = b.popup.update(b.cx, |p, _| p.focused_place()).unwrap();
    let middle = b.popup.update(b.cx, |p, _| p.middle_place());
    assert!(place.bottom() <= middle.bottom() && place.size.height > px(60.));
}

#[gpui::test]
fn a_tick_only_for_what_has_arrived(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    let added = Notice {
        id: 5,
        at_ms: 0,
        kind: NoticeKind::DeviceAdded {
            device: DeviceId([2; 32]),
            name: "Phone".into(),
            by: None,
            by_id: None,
        },
        others: 0,
    };
    let with = |last| View {
        last,
        notices: vec![added.clone()],
        devices: vec![device(2, "Phone", "Android", DeviceState::Connected)],
        ..first_run()
    };
    b.asked();
    b.view(with(None));
    assert_eq!(b.says("title"), "Paired with Phone");
    // The page says it already.
    assert_eq!(b.asked(), [Command::DismissNotice { id: 5 }]);
    let wants = "Copy something on either device.";
    assert_eq!(b.says("first-clip"), wants);
    for on_its_way in [
        Delivery::Waiting,
        Delivery::Sending { sent: 9, total: 9 },
        Delivery::Retrying,
    ] {
        b.view(with(copied(vec![(2, on_its_way)])));
        assert_eq!(b.says("first-clip"), wants, "{on_its_way:?}");
    }
    // Somebody else has it, which proves nothing about the phone.
    b.arrives(3, Way::There);
    assert_eq!(b.says("first-clip"), wants);
    // To copy something, people leave.
    b.show(false);
    b.show(true);
    assert_eq!(b.says("first-clip"), wants);
    b.arrives(2, Way::There);
    let done = b.node("first-clip").unwrap();
    assert!(done.live);
    assert_eq!(done.value, "It works. Phone has received a clip.");
    // It stays so, whatever is copied next.
    b.view(with(copied(vec![(2, Delivery::Waiting)])));
    b.arrives(2, Way::Here);
    assert_eq!(b.says("first-clip"), "It works. Phone has received a clip.");
    // Seen once, it has served its purpose.
    b.show(false);
    b.show(true);
    assert_eq!(b.says("title"), "Clip Sync");

    // Gone and paired again, it starts anew.
    b.view(offering());
    b.view(with(None));
    assert_eq!(b.says("first-clip"), wants);
    b.arrives(2, Way::Here);
    assert_eq!(b.says("first-clip"), "It works. A clip came from Phone.");
}

#[gpui::test]
fn the_first_copy_says_what_is_in_its_way(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    let with = |phone: Device, last| View {
        last,
        devices: vec![phone],
        ..first_run()
    };
    let phone = || device(2, "Phone", "Android", DeviceState::Connected);
    b.view(with(phone(), None));
    let refused = |reason| copied(vec![(2, Delivery::Refused { reason })]);
    for (reason, words) in [
        (
            RefusedBecause::Failed,
            "Phone could not take it. Copy something else.",
        ),
        (
            RefusedBecause::TooLarge,
            "Phone can't take anything that large. Copy something else.",
        ),
    ] {
        b.view(with(phone(), refused(reason)));
        assert_eq!(b.says("first-clip"), words);
    }
    let mut paused = phone();
    paused.paused = true;
    b.view(with(paused, None));
    assert_eq!(
        b.says("first-clip"),
        "Phone is paused. Resume it there first."
    );
    b.view(with(
        device(2, "Phone", "Android", DeviceState::Reconnecting),
        None,
    ));
    assert_eq!(b.says("first-clip"), "Waiting for Phone to connect.");
    // One came, and the clipboard here is stuck.
    b.view(with(phone(), None));
    b.lands(2);
    assert_eq!(b.says("first-clip"), "Copy something on either device.");
    b.cx.executor().advance_clock(Duration::from_millis(4100));
    assert_eq!(
        b.says("first-clip"),
        "A clip came from Phone, but the clipboard here didn't take it. Copy it again."
    );
    // It has the content, and that isn't enough.
    b.view(with(phone(), copied(vec![(2, Delivery::Received)])));
    assert!(!b.says("first-clip").starts_with("It works"));
    // Why something copied here went nowhere.
    for (why, words) in [
        (api::NotSent::TooLarge, "Not sent: it is over 50 MB."),
        (api::NotSent::Files, "Not sent: files stay on this Mac"),
        (
            api::NotSent::AppDidNotAnswer,
            "Not sent: the app you copied from",
        ),
    ] {
        b.view(View {
            notices: vec![Notice {
                id: 4,
                at_ms: 0,
                kind: NoticeKind::NotSent { why },
                others: 0,
            }],
            ..with(phone(), None)
        });
        let notice = b.node("NamedInteger(\"notice\", 4)").unwrap();
        assert!(notice.live && notice.value.starts_with(words), "{notice:?}");
    }
    // What is wrong with this Mac, as on the other pages.
    b.view(View {
        paused: true,
        clipboard: Access::Denied,
        port: None,
        ..with(phone(), None)
    });
    for id in ["no-access", "no-port", "paused"] {
        assert!(b.node(id).unwrap().live, "{id}");
    }
    b.asked();
    b.tab_to("resume");
    b.keys("enter");
    assert_eq!(b.asked(), [Command::SetPaused { paused: false }]);
    b.tab_to("fix-access");
    b.keys("enter");
    assert_eq!(b.system.asked().len(), 3);
}

#[gpui::test]
fn pairing_that_ends_with_the_popup_closed_is_not_lost(cx: &mut TestAppContext) {
    let alone = || View {
        devices: vec![device(2, "Phone", "Android", DeviceState::Connected)],
        ..first_run()
    };
    // Showing the code, entering one, and doing neither.
    for page in [None, Some(Page::Join(None)), Some(Page::Settings)] {
        let mut b = bench(cx, offering());
        if let Some(page) = page {
            let joins = matches!(page, Page::Join(_));
            b.go(page);
            if joins {
                b.cx.simulate_input("192.168.1.9");
            }
        }
        b.show(false);
        b.view(alone());
        b.show(true);
        assert_eq!(b.says("title"), "Paired with Phone");
        assert_eq!(b.says("first-clip"), "Copy something on either device.");
    }
    // But it interrupts nobody who is doing something else.
    let mut b = bench(cx, connected());
    b.keys("cmd-,");
    let mut more = connected();
    more.devices
        .push(device(9, "Tablet", "Android", DeviceState::Connected));
    b.view(more);
    assert_eq!(b.says("title"), "Settings");
}

fn pairs(all: Vec<Command>) -> Vec<Command> {
    let pairs = |c: &Command| {
        matches!(
            c,
            Command::PairWithLink { .. } | Command::PairWithCode { .. }
        )
    };
    all.into_iter().filter(pairs).collect()
}

/// Another link than `LINK`, to somewhere else.
fn other_link(n: u8) -> String {
    LINK.replace("192.168.1.24", &format!("192.168.1.{n}"))
}

#[gpui::test]
fn a_link_from_outside_only_asks(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    b.asked();
    assert!(b.opens(LINK));
    assert_eq!(b.says("title"), "Pair with this device?");
    // Not on the button that Return would press.
    assert_eq!(b.focused(), "popup");
    // Neither what somebody was typing at that moment, nor time, nor reopening.
    b.keys("enter space");
    b.cx.executor().advance_clock(Duration::from_secs(60));
    b.show(false);
    b.show(true);
    b.view(connected());
    assert_eq!(pairs(b.asked()), []);
    assert_eq!(b.says("title"), "Pair with this device?");
    b.tab_to_new("cancel");
    b.keys("enter");
    assert_eq!(
        (pairs(b.asked()), b.says("title")),
        (vec![], "Clip Sync".into())
    );
    b.opens(LINK);
    b.read_it();
    b.tab_to_new("pair-link");
    b.keys("enter");
    assert_eq!(
        pairs(b.asked()),
        [Command::PairWithLink { link: LINK.into() }]
    );
    b.view(View {
        attempt: Some(PairingAttempt::Failed {
            why: PairingError::Expired,
        }),
        ..connected()
    });
    assert!(b.says("wrong").contains("expired"));
}

#[gpui::test]
fn links_that_lead_nowhere(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    b.asked();
    // Without a trace.
    for bad in [
        "clipsync://pair?v=1&k=x",
        "clipsync:",
        "clipsync://other",
        "",
    ] {
        assert!(!b.opens(bad), "{bad}");
        assert_eq!((b.says("title"), b.asked()), ("Clip Sync".into(), vec![]));
    }
    let key = LINK
        .parse::<clipsync_core::pairing::PairLink>()
        .unwrap()
        .key;
    b.view(View {
        me: key,
        ..connected()
    });
    b.opens(LINK);
    assert_eq!(b.says("asked"), "That link belongs to this Mac.");
    b.tab_to("done");
    b.keys("enter");
    let mut known = connected();
    known.devices[1].id = key;
    b.view(known);
    b.go(Page::Home);
    b.opens(LINK);
    assert_eq!(b.says("asked"), "This Mac and Workshop are paired already.");
    b.read_it();
    b.keys("tab enter");
    assert_eq!(pairs(b.asked()), []);
}

/// A press counts only if it began on the button, and the page could be read.
#[gpui::test]
fn no_stray_click_pairs(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    // The middle of the button.
    let find = |b: &mut Bench, name: &str| {
        b.tab_to_new(name);
        b.nodes();
        let place = b.popup.update(b.cx, |p, _| p.focused_place());
        place.unwrap().center()
    };
    let (button, modifiers) = (MouseButton::Left, Modifiers::default());
    let down = |b: &mut Bench, position| {
        b.cx.simulate_event(MouseDownEvent {
            button,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        });
    };
    let up = |b: &mut Bench, position| {
        b.cx.simulate_event(MouseUpEvent {
            button,
            position,
            modifiers,
            click_count: 1,
        });
    };
    b.opens(LINK);
    b.opens(&other_link(77));
    // A double click on "Cancel" of the first, or on "Pair", meets the second.
    let place = find(&mut b, "pair-link");
    b.read_it();
    down(&mut b, place);
    b.go(Page::Home);
    assert_eq!(b.says("title"), "Pair with this device?");
    assert!(
        b.says("NamedInteger(\"address\", 1)")
            .contains("192.168.1.77")
    );
    b.read_it();
    assert_eq!(find(&mut b, "pair-link"), place);
    up(&mut b, place);
    assert_eq!(pairs(b.asked()), []);

    // Begun on "Remove", which is in the same place.
    b.go(Page::Remove(DeviceId([2; 32])));
    assert_eq!(find(&mut b, "remove-now"), place);
    down(&mut b, place);
    b.go(Page::Home);
    b.opens(LINK);
    b.read_it();
    up(&mut b, place);
    assert_eq!(pairs(b.asked()), []);

    // Too early, and it says so.
    b.go(Page::Home);
    b.opens(LINK);
    let name = |b: &mut Bench| {
        let all = b.nodes();
        let pair = all.iter().find(|n| n.id.contains("pair-link"));
        pair.unwrap().label.clone()
    };
    assert_eq!(name(&mut b), "Pair, in a moment");
    down(&mut b, place);
    up(&mut b, place);
    b.tab_to_new("pair-link");
    b.keys("enter");
    assert_eq!(pairs(b.asked()), []);
    b.read_it();
    assert_eq!(name(&mut b), "Pair");
    // Reopened, it has to be read again.
    b.show(false);
    b.show(true);
    assert_eq!(name(&mut b), "Pair, in a moment");
    b.read_it();
    down(&mut b, place);
    up(&mut b, place);
    assert_eq!(pairs(b.asked()).len(), 1);
}

#[gpui::test]
fn a_link_interrupts_nothing(cx: &mut TestAppContext) {
    let asks = |b: &mut Bench, n: u8| {
        assert_eq!(b.says("title"), "Pair with this device?");
        let all: Vec<_> = b.nodes().into_iter().map(|n| n.label).collect();
        let ip = format!("192.168.1.{n}:48653");
        assert!(all.iter().any(|l| l.starts_with(&ip)), "{ip} in {all:?}");
    };
    let cancel = |b: &mut Bench| {
        b.tab_to_new("cancel");
        b.keys("enter");
    };
    // Another question. The newest of those that come later is next.
    let mut b = bench(cx, connected());
    b.opens(LINK);
    b.opens(&other_link(2));
    b.opens(&other_link(3));
    asks(&mut b, 24);
    cancel(&mut b);
    asks(&mut b, 3);
    cancel(&mut b);
    assert_eq!(b.says("title"), "Clip Sync");

    // Removing something.
    b.go(Page::Remove(DeviceId([2; 32])));
    b.opens(LINK);
    assert_eq!(b.says("title"), "Remove Phone?");
    cancel(&mut b);
    asks(&mut b, 24);
    cancel(&mut b);

    // A name that is being typed.
    b.keys("cmd-,");
    b.tab_to("name");
    b.cx.simulate_input("x");
    b.asked();
    b.opens(LINK);
    assert_eq!((b.says("name"), b.asked()), ("Studiox".into(), vec![]));
    b.go(Page::Home);
    asks(&mut b, 24);
    cancel(&mut b);

    // Something typed for pairing, and pairing itself.
    b.go(Page::Join(None));
    b.cx.simulate_input("192.168.1.9");
    b.opens(LINK);
    b.show(false);
    b.opens(&other_link(4));
    b.show(true);
    assert_eq!(b.says("link"), "192.168.1.9");
    b.view(View {
        attempt: Some(PairingAttempt::Connecting),
        ..connected()
    });
    b.asked();
    b.opens(&other_link(5));
    b.show(false);
    b.show(true);
    assert_eq!(b.says("connecting"), "Connecting…");
    assert!(!b.asked().contains(&Command::CancelPairing));

    // The code that somebody is typing in elsewhere.
    let mut b = bench(cx, offering());
    b.opens(LINK);
    assert_eq!(
        (b.says("title"), b.engine.holds.get()),
        ("Pair a device".into(), 1)
    );
    // It pairs, and then it is the link's turn.
    b.view(connected());
    assert_eq!(b.says("title"), "Paired with Phone");
    b.tab_to("done");
    b.keys("enter");
    asks(&mut b, 24);
}

#[gpui::test]
fn a_link_names_all_it_leads_to(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let far = LINK.replace(
        "a=192.168.1.24:48653,vpn:100.64.1.2:48653",
        "a=192.168.1.24:1,10.0.0.7:2,vpn:100.64.1.2:3,8.8.4.4:4,[2001:db8::1]:5,vpn:9.9.9.9:6,[fd00::1]:7",
    );
    assert!(b.opens(&far));
    let all = b.nodes();
    let all = all.iter().filter(|n| n.id.contains("address"));
    let all: Vec<_> = all.map(|n| n.value.as_str()).collect();
    assert_eq!(
        all,
        [
            "8.8.4.4:4, on the internet",
            "[2001:db8::1]:5, on the internet",
            // Whatever the link calls it.
            "9.9.9.9:6, on the internet",
            "100.64.1.2:3, VPN",
            "192.168.1.24:1",
            "10.0.0.7:2",
            "[fd00::1]:7",
        ]
    );
}

#[gpui::test]
fn removing_asks_first(cx: &mut TestAppContext) {
    let removes = |all: Vec<Command>| {
        let removes = |c: &Command| matches!(c, Command::RemoveDevice { .. });
        all.into_iter().filter(removes).collect::<Vec<_>>()
    };
    let mut b = bench(cx, connected());
    let phone = DeviceId([2; 32]);
    let ask = |b: &mut Bench| {
        b.tab_to(&phone.to_text());
        b.keys("enter");
        b.tab_to(&format!("{}-remove", phone.to_text()));
        b.keys("enter");
        assert_eq!(b.says("title"), "Remove Phone?");
        assert_eq!(removes(b.asked()), []);
    };
    ask(&mut b);
    // Return right after it does nothing.
    b.keys("enter");
    assert_eq!(removes(b.asked()), []);
    b.tab_to_new("cancel");
    b.keys("enter");
    assert_eq!(
        (removes(b.asked()), b.says("title")),
        (vec![], "Clip Sync".into())
    );

    ask(&mut b);
    let more = b.node("introduced").unwrap();
    assert_eq!(
        (more.label.as_str(), more.on),
        ("Also remove MacBook Air", Some(false))
    );
    assert!(b.says("comes-back").contains("can bring it back"));
    b.tab_to_new("remove-now");
    b.keys("enter");
    let command = |and_introduced| Command::RemoveDevice {
        device: phone,
        and_introduced,
    };
    assert_eq!(removes(b.asked()), [command(false)]);
    ask(&mut b);
    b.tab_to("introduced");
    b.keys("space");
    assert_eq!(b.node("introduced").unwrap().on, Some(true));
    assert!(b.node("comes-back").is_none());
    b.tab_to_new("remove-now");
    b.keys("enter");
    assert_eq!(removes(b.asked()), [command(true)]);
    // The next one starts from the beginning.
    ask(&mut b);
    assert_eq!(b.node("introduced").unwrap().on, Some(false));

    // It goes while the question is there, and what the user did needs no notice.
    let mut fewer = connected();
    fewer.devices.remove(0);
    let name = "Phone".into();
    let kind = NoticeKind::DeviceRemoved {
        device: phone,
        name,
        by: None,
        by_id: None,
    };
    fewer.notices = vec![Notice {
        id: 7,
        at_ms: 0,
        kind,
        others: 0,
    }];
    fewer.notices.push(Notice {
        id: 6,
        at_ms: 0,
        kind: NoticeKind::DeviceAdded {
            device: phone,
            name: "Phone".into(),
            by: None,
            by_id: None,
        },
        others: 0,
    });
    b.view(fewer);
    assert_eq!(b.says("title"), "Clip Sync");
    assert!(b.node("NamedInteger(\"notice\", 7)").is_none());
    let asked = b.asked();
    for id in [6, 7] {
        assert!(asked.contains(&Command::DismissNotice { id }), "{id}");
    }
    b.keyboard_lives();
}

#[gpui::test]
fn the_last_clip_can_be_fetched(cx: &mut TestAppContext) {
    let mut view = connected();
    view.devices[0].has_older_clip = true;
    view.devices[2].has_older_clip = true;
    let mut b = bench(cx, view);
    let [phone, air] = [2, 4].map(|n| DeviceId([n; 32]));
    b.tab_to(&phone.to_text());
    b.keys("enter");
    assert!(
        b.says(&format!("{}-detail", phone.to_text()))
            .contains("Has a clip from earlier")
    );
    b.asked();
    b.tab_to(&format!("{}-get", phone.to_text()));
    b.keys("enter");
    assert_eq!(b.asked(), [Command::GetLastClip { device: phone }]);
    // Not from one that is asleep.
    b.tab_to(&phone.to_text());
    b.keys("down down enter");
    assert!(b.node(&format!("{}-remove", air.to_text())).is_some());
    assert!(b.node(&format!("{}-get", air.to_text())).is_none());
}

#[gpui::test]
fn notices_offer_what_helps(cx: &mut TestAppContext) {
    use NoticeKind::*;
    let mut b = bench(cx, connected());
    let (air, name) = (DeviceId([4; 32]), || "MacBook Air".to_string());
    let by = || Some("Phone".to_string());
    for (kind, start, actions) in [
        (
            DeviceAdded {
                device: air,
                name: name(),
                by: None,
                by_id: None,
            },
            "Paired with MacBook Air.",
            &["undo"][..],
        ),
        (
            DeviceAdded {
                device: air,
                name: name(),
                by: by(),
                by_id: Some(DeviceId([2; 32])),
            },
            "Phone added MacBook Air. If that wasn't you, remove Phone here too.",
            &["undo", "remove-by"],
        ),
        (
            DeviceRemoved {
                device: DeviceId([8; 32]),
                name: "Tablet".into(),
                by: by(),
                by_id: Some(DeviceId([2; 32])),
            },
            "Phone removed Tablet. If that wasn't you, remove Phone here too.",
            &["remove-by"],
        ),
        (
            RemovedByOther {
                name: "Tablet".into(),
            },
            "Tablet removed this Mac.",
            &[],
        ),
        (NotSaved, "Can't save to the disk.", &[]),
        (
            NotSent {
                why: api::NotSent::TooLarge,
            },
            "Not sent: it is over 50 MB.",
            &[],
        ),
        (
            NotSent {
                why: api::NotSent::Files,
            },
            "Not sent: files stay",
            &[],
        ),
        (
            NotSent {
                why: api::NotSent::AppDidNotAnswer,
            },
            "Not sent: the app you copied from",
            &[],
        ),
        (
            NotSent {
                why: api::NotSent::RewriteLoop,
            },
            "Not sent: another app",
            &[],
        ),
        (ClipboardFailed, "The clipboard failed once.", &[]),
    ] {
        let notices = vec![Notice {
            id: 1,
            at_ms: 0,
            kind,
            others: 0,
        }];
        b.view(View {
            notices,
            ..connected()
        });
        let words = b.says("NamedInteger(\"notice\", 1)");
        assert!(words.starts_with(start) && words.ends_with('.'), "{words}");
        for a in ["undo", "remove-by", "dismiss"] {
            let there = b.node(&format!("NamedInteger(\"{a}\", 1)")).is_some();
            assert_eq!(
                there,
                a == "dismiss" || actions.contains(&a),
                "{a} for {words}"
            );
        }
        b.asked();
        if actions.contains(&"undo") {
            b.tab_to("NamedInteger(\"undo\", 1)");
            b.keys("enter");
            let undo = Command::RemoveDevice {
                device: air,
                and_introduced: false,
            };
            assert_eq!(b.asked(), [undo, Command::DismissNotice { id: 1 }]);
        }
        if actions.contains(&"remove-by") {
            b.tab_to("NamedInteger(\"remove-by\", 1)");
            b.keys("enter");
            assert_eq!(b.says("title"), "Remove Phone?");
            b.go(Page::Home);
        }
    }
    // With the last pairing gone it is the pairing page that has to say why.
    let kind = RemovedByOther {
        name: "Phone".into(),
    };
    let notices = vec![Notice {
        id: 2,
        at_ms: 0,
        kind,
        others: 0,
    }];
    b.view(View {
        notices,
        ..offering()
    });
    assert_eq!(b.says("title"), "Pair a device");
    assert!(
        b.says("NamedInteger(\"notice\", 2)")
            .starts_with("Phone removed this Mac.")
    );
}

#[gpui::test]
fn the_name_is_edited_in_place(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    b.keys("cmd-,");
    assert_eq!(b.says("name"), "Studio");
    assert_eq!(b.tab_order(), ["back", "name", "at-login", "quit"]);
    b.asked();
    b.tab_to("name");
    b.keys("enter");
    assert_eq!(b.asked(), [], "nothing has changed");
    let set = |name: Option<&str>| Command::SetName {
        name: name.map(String::from),
    };
    b.keys("cmd-a");
    b.cx.simulate_input("Desk ");
    b.keys("enter");
    assert_eq!(b.asked(), [set(Some("Desk"))]);
    b.view(View {
        name: "Desk".into(),
        ..connected()
    });
    assert_eq!(b.says("name"), "Desk");
    // Leaving the field is enough. Nothing in it means the Mac's own name.
    b.keys("cmd-a backspace tab");
    assert_eq!(b.asked(), [set(None)]);
    b.view(View {
        name: "MacBook".into(),
        ..connected()
    });
    assert_eq!(b.says("name"), "MacBook");
    b.tab_to("name");
    b.keys("end");
    b.cx.simulate_input("!");
    b.show(false);
    assert_eq!(b.asked(), [set(Some("MacBook!"))]);
}

#[gpui::test]
fn open_at_login_is_what_macos_says(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let nothing = Vec::<String>::new();
    b.keys("cmd-,");
    assert_eq!(b.node("at-login").unwrap().on, Some(false));
    assert_eq!(b.system.asked(), nothing);
    b.tab_to("at-login");
    b.keys("space");
    assert_eq!(b.system.asked(), ["at login: true"]);
    assert_eq!(b.node("at-login").unwrap().on, Some(true));
    // Changed in System Settings meanwhile.
    b.system.at_login.set(AtLogin::NeedsApproval);
    b.show(false);
    b.show(true);
    b.keys("cmd-,");
    assert_eq!(b.node("at-login").unwrap().on, Some(true));
    assert!(b.says("login-note").contains("allow"));
    b.tab_to("approve");
    b.keys("enter");
    assert_eq!(b.system.asked(), ["settings: LoginItems"]);
    // macOS refuses.
    b.system.at_login.set(AtLogin::Off);
    b.system.refuses.set(Some("No."));
    b.go(Page::Settings);
    b.tab_to("at-login");
    b.keys("space");
    assert_eq!(b.node("at-login").unwrap().on, Some(false));
    let note = b.node("login-note").unwrap();
    assert!(note.live && note.value == "No.");
    // Nothing to press where it can't work.
    b.system.at_login.set(AtLogin::Unavailable("Move it."));
    b.go(Page::Settings);
    assert!(b.node("at-login").is_none());
    assert_eq!(b.says("login-note"), "Move it.");
    b.system.asked();
    // And nobody has to touch it to get through the first run.
    b.go(Page::Home);
    b.view(offering());
    b.system.at_login.set(AtLogin::Off);
    b.view(connected());
    assert_eq!(b.node("at-login").unwrap().on, Some(false));
    assert_eq!(b.system.asked(), nothing);
}

#[gpui::test]
fn helps_with_the_clipboard_until_it_is_allowed(cx: &mut TestAppContext) {
    let denied = View {
        clipboard: Access::NeedsUser,
        ..connected()
    };
    let nothing = Vec::<String>::new();
    let mut b = bench(cx, denied.clone());
    assert_eq!(b.system.asked(), nothing, "nothing happens by itself");
    let start = [
        "watch the clipboard: true",
        "ask for the clipboard",
        "settings: Clipboard",
    ];
    b.tab_to("fix-access");
    b.keys("enter");
    assert_eq!(b.system.asked(), start);
    assert!(b.says("no-access").contains("Choose “Always Allow”"));
    // System Settings comes to the front, and it goes on looking.
    b.show(false);
    b.view(denied.clone());
    assert_eq!(b.system.asked(), nothing);
    b.view(connected());
    assert_eq!(b.system.asked(), ["watch the clipboard: false"]);
    b.show(true);
    assert!(b.node("no-access").is_none());
    // Somebody who changes their mind isn't watched for ever.
    b.view(denied);
    b.tab_to("fix-access");
    b.keys("enter");
    assert_eq!(b.system.asked(), start);
    b.cx.executor().advance_clock(Duration::from_secs(301));
    b.cx.run_until_parked();
    assert_eq!(b.system.asked(), ["watch the clipboard: false"]);
}

#[gpui::test]
fn says_when_macos_keeps_it_off_the_network(cx: &mut TestAppContext) {
    let refused = |v: View| View {
        network_refused: true,
        ..v
    };
    let mut b = bench(cx, refused(offering()));
    assert!(b.says("no-network").contains("Local Network"));
    b.tab_to("fix-network");
    b.keys("enter");
    assert_eq!(b.system.asked(), ["settings: LocalNetwork"]);
    // Also beside the error that comes of it.
    b.go(Page::Join(None));
    b.view(View {
        attempt: Some(PairingAttempt::Failed {
            why: PairingError::Unreachable,
        }),
        ..refused(offering())
    });
    assert!(b.node("wrong").is_some() && b.node("no-network").is_some());
    // Nothing needs explaining while something works, over a VPN perhaps.
    b.go(Page::Home);
    b.view(refused(connected()));
    b.go(Page::Home);
    assert!(b.node("no-network").is_none());
}

/// Return on "Dismiss", and once more by accident.
#[gpui::test]
fn return_twice_changes_nothing_else(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let added = |id| Notice {
        id,
        at_ms: 0,
        kind: NoticeKind::DeviceAdded {
            device: DeviceId([4; 32]),
            name: "MacBook Air".into(),
            by: Some("Phone".into()),
            by_id: Some(DeviceId([2; 32])),
        },
        others: 0,
    };
    let with = |notices: Vec<Notice>| View {
        notices,
        ..connected()
    };
    b.view(with(vec![not_saved(1), added(2), added(3)]));
    b.tab_to("NamedInteger(\"dismiss\", 2)");
    b.asked();
    b.keys("enter");
    b.view(with(vec![not_saved(1), added(3)]));
    assert_eq!(b.focused(), "NamedInteger(\"dismiss\", 3)");
    b.keys("enter");
    // The one before, as there is none after it.
    b.view(with(vec![not_saved(1)]));
    assert_eq!(b.focused(), "NamedInteger(\"dismiss\", 1)");
    b.keys("enter");
    b.view(with(vec![]));
    assert_eq!(b.focused(), "popup");
    b.keys("enter space");
    let dismissed = [2, 3, 1].map(|id| Command::DismissNotice { id });
    assert_eq!(b.asked(), dismissed);
    // From "Undo" it goes nowhere near another one.
    b.view(with(vec![added(4), added(5)]));
    b.tab_to("NamedInteger(\"undo\", 4)");
    b.view(with(vec![added(5)]));
    assert_eq!(b.focused(), "popup");
}

#[gpui::test]
fn a_notice_goes_by_ids_and_not_by_names(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    let added = |others| Notice {
        id: 1,
        at_ms: 0,
        kind: NoticeKind::DeviceAdded {
            device: DeviceId([4; 32]),
            name: "MacBook Air".into(),
            by: Some("Phone".into()),
            by_id: Some(DeviceId([2; 32])),
        },
        others,
    };
    // The one that did it is called something else now, and another has its name.
    let mut renamed = connected();
    renamed.devices[0].name = "Pixel".into();
    renamed.devices[1].name = "Phone".into();
    renamed.notices = vec![added(0)];
    b.view(renamed.clone());
    b.tab_to("NamedInteger(\"remove-by\", 1)");
    b.keys("enter");
    assert_eq!(b.says("title"), "Remove Pixel?");
    // It is about what that one added, so those go too unless the user objects.
    assert_eq!(b.node("introduced").unwrap().on, Some(true));
    b.go(Page::Home);
    renamed.devices.remove(0);
    b.view(renamed);
    assert!(b.node("NamedInteger(\"remove-by\", 1)").is_none());

    // Undo would take back one of several.
    let mut several = connected();
    several.notices = vec![added(3)];
    b.view(several.clone());
    assert!(b.node("NamedInteger(\"undo\", 1)").is_none());
    assert!(b.node("NamedInteger(\"remove-by\", 1)").is_some());
    b.asked();
    several.devices.remove(2);
    b.view(several);
    assert!(b.node("NamedInteger(\"notice\", 1)").is_some());
    assert_eq!(b.asked(), []);
}

#[gpui::test]
fn fetching_a_clip_says_how_it_goes(cx: &mut TestAppContext) {
    let older = |change: fn(&mut View)| {
        let mut v = connected();
        v.devices[0].has_older_clip = true;
        change(&mut v);
        v
    };
    let phone = DeviceId([2; 32]).to_text();
    let (get, says) = (format!("{phone}-get"), format!("{phone}-fetch"));
    let mut b = bench(cx, older(|_| ()));
    b.tab_to(&phone);
    b.keys("enter");
    let ask = |b: &mut Bench| {
        b.view(older(|_| ()));
        b.tab_to(&get);
        b.keys("enter");
        assert_eq!(b.says(&says), "The last clip is on its way…");
        assert!(b.node(&get).is_none());
    };
    ask(&mut b);
    b.arrives(3, Way::Here);
    b.arrives(2, Way::There);
    assert_eq!(b.says(&says), "The last clip is on its way…");
    b.arrives(2, Way::Here);
    assert!(b.node(&says).unwrap().live);
    assert_eq!(b.says(&says), "The last clip is here now.");
    type Change = fn(&mut View);
    let failures: [(Change, &str); 3] = [
        (
            |v| v.paused = true,
            "It can't come while syncing is paused.",
        ),
        (|v| v.devices[0].paused = true, "That device is paused."),
        (
            |v| v.devices[0].state = DeviceState::Reconnecting,
            "The connection was lost. Try again later.",
        ),
    ];
    for (change, words) in failures {
        ask(&mut b);
        b.view(older(change));
        assert_eq!(b.says(&says), words);
        assert!(b.node(&get).is_none(), "not offered while it can't work");
    }
    ask(&mut b);
    b.cx.executor().advance_clock(Duration::from_secs(31));
    assert_eq!(b.says(&says), "It didn't come. Try again.");
    assert!(b.node(&get).is_some());
    // Both have the same already, so nothing is sent.
    ask(&mut b);
    let mut same = connected();
    same.last.as_mut().unwrap().id = ClipId([8; 16]);
    b.view(same);
    assert!(b.says(&says).starts_with("This Mac has it already"));

    // The content is complete, and the clipboard is still to take it.
    ask(&mut b);
    b.lands(2);
    b.view(older(|v| v.devices[0].has_older_clip = false));
    assert_eq!(b.says(&says), "The last clip is on its way…");
    b.cx.executor().advance_clock(Duration::from_millis(4100));
    assert!(b.says(&says).contains("the clipboard here didn't take it"));
    // The engine tries again, and this time it works.
    b.arrives(2, Way::Here);
    assert_eq!(b.says(&says), "The last clip is here now.");
    // The user copied something at that moment. Nothing has failed then.
    ask(&mut b);
    b.lands(2);
    b.now.set(NOW + 1000);
    let mut newer = older(|_| ());
    newer.last.as_mut().unwrap().at_ms = NOW + 1000;
    b.view(newer);
    b.cx.executor().advance_clock(Duration::from_millis(4100));
    assert_eq!(b.says(&says), "Something newer was copied here.");
}

/// What a link would cover is the answer to something the user has asked for.
#[gpui::test]
fn a_link_waits_for_a_clip_that_is_being_fetched(cx: &mut TestAppContext) {
    let mut view = connected();
    view.devices[0].has_older_clip = true;
    let mut b = bench(cx, view);
    let phone = DeviceId([2; 32]).to_text();
    let says = format!("{phone}-fetch");
    b.tab_to(&phone);
    b.keys("enter");
    b.tab_to(&format!("{phone}-get"));
    b.keys("enter");
    b.opens(LINK);
    assert_eq!(b.says(&says), "The last clip is on its way…");
    // Not lost by closing the popup either, whenever the link comes.
    b.show(false);
    b.opens(&other_link(3));
    b.arrives(2, Way::Here);
    b.show(true);
    assert_eq!(b.says(&says), "The last clip is here now.");
    b.opens(&other_link(4));
    assert_eq!(b.says(&says), "The last clip is here now.");
    // Now it has been seen.
    b.show(false);
    b.show(true);
    assert_eq!(b.says("title"), "Pair with this device?");
    assert!(
        b.says("NamedInteger(\"address\", 1)")
            .contains("192.168.1.4")
    );
}

#[gpui::test]
fn escape_takes_back_a_name(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    b.keys("cmd-,");
    b.tab_to("name");
    b.cx.simulate_input("x");
    b.asked();
    b.keys("escape");
    assert_eq!((b.says("name"), b.said.take()), ("Studio".into(), vec![]));
    b.keys("escape");
    assert_eq!(b.said.take(), [Ask::Close]);
    b.show(false);
    assert!(
        !b.asked()
            .iter()
            .any(|c| matches!(c, Command::SetName { .. }))
    );
}

#[gpui::test]
fn an_empty_form_is_not_kept(cx: &mut TestAppContext) {
    let mut b = bench(cx, connected());
    for page in [
        Page::Join(None),
        Page::Join(Some(near(1, "Workshop", "Linux"))),
    ] {
        b.go(page);
        b.show(false);
        b.show(true);
        assert_eq!(b.says("title"), "Clip Sync");
    }
}

/// The popup closes right after the click, before there is a new link.
#[gpui::test]
fn a_copied_link_outlives_the_popup(cx: &mut TestAppContext) {
    let mut b = bench(cx, offering());
    b.tab_to("copy");
    b.keys("enter");
    b.show(false);
    assert_eq!(b.engine.holds.get(), 1);
    let fresh = LINK.replace("AAEC", "BBBB");
    let mut view = offering();
    view.pairing.as_mut().unwrap().link = fresh.clone();
    b.view(view);
    assert_eq!(b.clipboard.contents().as_text(), Some(&*fresh));
    b.cx.executor().advance_clock(Duration::from_secs(60));
    assert_eq!(b.engine.holds.get(), 1);
    // The Mac slept for a while. Its clock went on, and the timers didn't.
    b.now.set(NOW + 3_600_000);
    b.cx.executor().advance_clock(Duration::from_secs(5));
    b.cx.run_until_parked();
    assert_eq!(b.engine.holds.get(), 0);
}

/// A context that draws, though no window appears.
fn drawing() -> HeadlessAppContext {
    let text = Arc::new(gpui_platform_apple::AppleTextSystem::new());
    HeadlessAppContext::with_platform(text, Arc::new(()), || {
        gpui_platform::current_headless_renderer()
    })
}

#[derive(Clone)]
struct Scene {
    view: View,
    page: Page,
    typed: Option<(&'static str, &'static str)>,
    keys: &'static str,
    room: Option<f32>,
    at_login: AtLogin,
    arrived: Option<Way>,
    open_link: Option<&'static str>,
    /// What there was before `view`, if it was something else.
    before: Option<View>,
}

fn scene(view: View) -> Scene {
    Scene {
        view,
        page: Page::Home,
        typed: None,
        keys: "",
        room: None,
        at_login: AtLogin::Off,
        arrived: None,
        open_link: None,
        before: None,
    }
}

/// Draws it the way the display would, at two pixels a point.
fn draw(cx: &mut HeadlessAppContext, s: &Scene, theme: Theme) -> image::RgbaImage {
    cx.update(|cx| {
        cx.set_global(theme);
        cx.bind_keys(popup::keys());
    });
    let make = |cx: &mut HeadlessAppContext, height: f32| -> WindowHandle<Popup> {
        let window = cx
            .open_window(size(WIDTH, px(height)), |window, cx| {
                cx.new(|cx| Popup::new(Rc::new(|| NOW), window, cx))
            })
            .unwrap();
        cx.simulate_window_scale_factor_change(window.into(), 2.);
        let s = s.clone();
        cx.update(|cx| {
            window.update(cx, |p, window, cx| {
                let (engine, by_hand) = (Remember::default(), FakeClipboard::new());
                let system = Pretend::new(None);
                system.at_login.set(s.at_login);
                p.started(
                    Rc::new(engine),
                    Arc::new(by_hand),
                    Rc::new(system),
                    Arc::new(s.before.unwrap_or(s.view.clone())),
                    cx,
                );
                if let Some(room) = s.room {
                    p.set_room(px(room));
                }
                p.set_shown(true, window, cx);
                p.go(s.page, window, cx);
                p.set_view(Arc::new(s.view), window, cx);
                if let Some(way) = s.arrived {
                    p.arrived(DeviceId([2; 32]), way, cx);
                }
                if let Some(link) = s.open_link {
                    p.opened_link(link.into(), window, cx);
                }
                if let Some((link, code)) = s.typed {
                    p.type_in(link, code, cx);
                }
            })
        })
        .unwrap();
        let redraw = |cx: &mut HeadlessAppContext| {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, w, cx| w.draw(cx).clear(cx))
                .unwrap();
        };
        redraw(cx);
        for key in s.keys.split_whitespace() {
            let keystroke = Keystroke::parse(key).unwrap();
            cx.update_window(window.into(), |_, w, cx| {
                w.dispatch_keystroke(keystroke.clone(), cx);
                w.dispatch_event(gpui::PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
            })
            .unwrap();
            redraw(cx);
            redraw(cx);
        }
        window
    };
    let window = make(cx, 480.);
    let height = cx.update(|cx| window.read(cx).unwrap().height());
    let window = make(cx, height.into());
    cx.capture_screenshot(window.into()).unwrap()
}

/// How many pixels differ inside of an area given in points.
fn differ(a: &image::RgbaImage, b: &image::RgbaImage, x: f32, y: f32, w: f32, h: f32) -> usize {
    let mut n = 0;
    for x in (x * 2.) as u32..((x + w) * 2.) as u32 {
        for y in (y * 2.) as u32..((y + h) * 2.) as u32 {
            n += usize::from(a.get_pixel(x, y) != b.get_pixel(x, y));
        }
    }
    n
}

#[test]
fn what_only_a_picture_shows() {
    let cx = &mut drawing();
    let theme = Theme::standard(false);
    // The ring around whatever the keyboard is on.
    let plain = draw(cx, &scene(connected()), theme);
    let (width, height) = (320., plain.height() as f32 / 2.);
    for tabs in ["tab", "tab tab", "tab tab tab", "tab tab tab tab"] {
        let keys = Scene {
            keys: tabs,
            ..scene(connected())
        };
        let ringed = draw(cx, &keys, theme);
        let changed = differ(&plain, &ringed, 0., 0., width, height);
        assert!(
            changed > 200,
            "{changed} pixels show the focus after {tabs}"
        );
    }
    // A title is there once. To its right is nothing, up to the settings icon.
    let page = |page: Page| Scene {
        page,
        ..scene(connected())
    };
    let phone = DeviceId([2; 32]);
    for (shown, from) in [
        (scene(connected()), 86.),
        (scene(offering()), 110.),
        (page(Page::Remove(phone)), 132.),
        (page(Page::Paired(phone)), 148.),
    ] {
        let image = draw(cx, &shown, theme);
        let ground = *image.get_pixel(1, 1);
        let blank = image::RgbaImage::from_pixel(image.width(), image.height(), ground);
        let more = differ(&image, &blank, from, 16., 280. - from, 28.);
        let title = differ(&image, &blank, 16., 16., from - 16., 28.);
        assert!(
            more == 0 && title > 100,
            "{more} after {from}, {title} before"
        );
    }
    // However long a name is, one can see that it is a question.
    let mut long = |name: &str| {
        let mut view = connected();
        view.devices[0].name = name.into();
        let asks = Scene {
            page: Page::Remove(phone),
            ..scene(view)
        };
        draw(cx, &asks, theme)
    };
    let (a, b) = (long(&"W".repeat(60)), long(&"W".repeat(61)));
    assert_eq!(differ(&a, &b, 0., 0., 320., 44.), 0);
    let ground = *a.get_pixel(1, 1);
    let blank = image::RgbaImage::from_pixel(a.width(), a.height(), ground);
    // The last ten points are the question mark, which is no wider.
    let mark = differ(&a, &blank, 294., 16., 10., 28.);
    assert!((20..200).contains(&mark), "{mark}");
    // A long platform leaves room for the name.
    let near = |platform| {
        let nearby = vec![near(1, "Workshop", platform)];
        scene(View {
            nearby,
            ..offering()
        })
    };
    let short = draw(cx, &near("Linux"), theme);
    let long = draw(cx, &near("SomeVeryLongDistributionNameLinux 26.04"), theme);
    assert_eq!(short.dimensions(), long.dimensions());
    let bottom = short.height() as f32 / 2. - 110.;
    assert!(differ(&short, &long, 0., bottom, width, 60.) > 50);
    assert_eq!(differ(&short, &long, 0., bottom, 110., 60.), 0);
}

#[test]
#[ignore = "writes docs/screenshots"]
fn pictures() {
    let cx = &mut drawing();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/screenshots");
    std::fs::create_dir_all(&dir).unwrap();
    let nearby = |n: usize| View {
        nearby: [
            ("Workshop", "Linux"),
            ("Studio display", "macOS"),
            ("Living room", "Linux"),
            ("Server", "SomeVeryLongDistributionName 26.04"),
            ("Office", "Linux"),
            ("Old laptop", "Linux"),
        ][..n]
            .iter()
            .enumerate()
            .map(|(i, (name, platform))| near(i, name, platform))
            .collect(),
        ..offering()
    };
    let failed = |why| View {
        attempt: Some(PairingAttempt::Failed { why }),
        ..first_run()
    };
    let trouble = View {
        clipboard: Access::Denied,
        notices: vec![not_saved(1)],
        ..connected()
    };
    let mut older = connected();
    older.devices[0].has_older_clip = true;
    let added = View {
        notices: vec![
            Notice {
                id: 1,
                at_ms: 0,
                kind: NoticeKind::DeviceAdded {
                    device: DeviceId([4; 32]),
                    name: "MacBook Air".into(),
                    by: Some("Phone".into()),
                    by_id: Some(DeviceId([2; 32])),
                },
                others: 0,
            },
            Notice {
                id: 2,
                at_ms: 0,
                kind: NoticeKind::NotSent {
                    why: api::NotSent::Files,
                },
                others: 0,
            },
        ],
        ..connected()
    };
    let mut long_name = connected();
    long_name.devices[0].name = "The old computer in the workshop upstairs".into();
    let scenes = [
        ("pairing", scene(offering())),
        ("pairing-nearby", scene(nearby(1))),
        ("pairing-many-nearby", scene(nearby(6))),
        ("connected", scene(connected())),
        (
            "device-opened",
            Scene {
                keys: "tab tab down down enter",
                ..scene(connected())
            },
        ),
        ("every-state", scene(all_states())),
        (
            "small-screen",
            Scene {
                room: Some(480.),
                ..scene(all_states())
            },
        ),
        (
            "wrong-code",
            Scene {
                page: Page::Join(None),
                typed: Some(("192.168.1.24:48653", "482913")),
                ..scene(failed(PairingError::WrongCode))
            },
        ),
        ("no-access", scene(trouble)),
        (
            "settings",
            Scene {
                page: Page::Settings,
                ..scene(connected())
            },
        ),
        (
            "paired",
            Scene {
                view: View {
                    last: None,
                    ..connected()
                },
                before: Some(offering()),
                ..scene(connected())
            },
        ),
        (
            "paired-refused",
            Scene {
                before: Some(offering()),
                ..scene(View {
                    paused: true,
                    last: copied(vec![(
                        2,
                        Delivery::Refused {
                            reason: RefusedBecause::TooLarge,
                        },
                    )]),
                    ..connected()
                })
            },
        ),
        (
            "paired-works",
            Scene {
                arrived: Some(Way::There),
                before: Some(offering()),
                ..scene(connected())
            },
        ),
        (
            "remove",
            Scene {
                page: Page::Remove(DeviceId([2; 32])),
                ..scene(connected())
            },
        ),
        (
            "link-opened",
            Scene {
                open_link: Some(
                    "clipsync://pair?v=1&k=3q2-7wABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhs&\
                     s=AAECAwQFBgcICQoLDA0ODw&\
                     a=192.168.1.24:48653,8.8.4.4:48653,vpn:100.64.1.2:48653&e=1798200000",
                ),
                ..scene(connected())
            },
        ),
        (
            "remove-long-name",
            Scene {
                page: Page::Remove(DeviceId([2; 32])),
                ..scene(long_name)
            },
        ),
        (
            "row-not-reachable",
            Scene {
                keys: "tab tab enter",
                ..scene(View {
                    devices: vec![unreachable(2, "Kitchen", Unreachable::NotRunning)],
                    last: None,
                    ..connected()
                })
            },
        ),
        (
            "fetching",
            Scene {
                keys: "tab tab enter tab enter",
                ..scene(older.clone())
            },
        ),
        (
            "settings-approval",
            Scene {
                page: Page::Settings,
                at_login: AtLogin::NeedsApproval,
                ..scene(connected())
            },
        ),
        (
            "settings-unavailable",
            Scene {
                page: Page::Settings,
                at_login: AtLogin::Unavailable("Move Clip Sync to the Applications folder first."),
                ..scene(connected())
            },
        ),
        ("notices", scene(added)),
        (
            "no-network",
            scene(View {
                network_refused: true,
                ..offering()
            }),
        ),
        (
            "allowing",
            Scene {
                keys: "tab tab enter",
                ..scene(View {
                    clipboard: Access::Denied,
                    ..connected()
                })
            },
        ),
        (
            "last-clip",
            Scene {
                keys: "tab tab enter",
                ..scene(older)
            },
        ),
    ];
    for (name, scene) in &scenes {
        for (look, theme) in [
            ("light", Theme::standard(false)),
            ("dark", Theme::standard(true)),
        ] {
            let image = draw(cx, scene, theme);
            image.save(dir.join(format!("{name}-{look}.png"))).unwrap();
        }
    }
    let more = Theme {
        contrast: true,
        ..Theme::standard(false)
    };
    let image = draw(cx, &scene(connected()), more.readable());
    image.save(dir.join("connected-contrast.png")).unwrap();
}
