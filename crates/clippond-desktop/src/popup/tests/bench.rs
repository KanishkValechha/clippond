//! The popup on a bench: an engine that only remembers, and what a screen reader finds.

use super::*;
use crate::controls::LIVE_MARKS;
use gpui::{Bounds, Pixels, accesskit::Live};
use serde_json::Value;

/// An engine that only remembers what it was asked.
#[derive(Clone, Default)]
pub(super) struct FakeEngine {
    pub(super) asked: Rc<RefCell<Vec<Command>>>,
    pub(super) holds: Rc<Cell<i32>>,
    pub(super) held: Rc<Cell<i32>>,
}

struct Hold(Rc<Cell<i32>>);
impl Drop for Hold {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

impl Backend for FakeEngine {
    fn send(&self, command: Command) {
        self.asked.borrow_mut().push(command);
    }
    fn hold_pairing(&self) -> Box<dyn Any> {
        self.holds.set(self.holds.get() + 1);
        self.held.set(self.held.get() + 1);
        Box::new(Hold(self.holds.clone()))
    }
}

pub(super) struct Bench<'a> {
    pub(super) popup: Entity<Popup>,
    pub(super) engine: FakeEngine,
    pub(super) said: Rc<RefCell<Vec<PopupEvent>>>,
    pub(super) clipboard: FakeClipboard,
    pub(super) system: Rc<FakeSystem>,
    pub(super) now: Rc<Cell<u64>>,
    pub(super) cx: &'a mut VisualTestContext,
}

/// The popup, open, with a screen reader attached.
pub(super) fn bench(cx: &mut TestAppContext, view: View) -> Bench<'_> {
    let engine = FakeEngine::default();
    let said = Rc::<RefCell<Vec<PopupEvent>>>::default();
    let clipboard = FakeClipboard::new();
    let system = Rc::new(FakeSystem::new(Some(clipboard.clone())));
    let now = Rc::new(Cell::new(NOW));
    cx.update(|cx| {
        cx.bind_keys(keys());
        cx.bind_keys(field::keys());
        cx.set_global(Theme::standard(false));
    });
    let clock = now.clone();
    let (popup, cx) = cx.add_window_view(move |window, cx| {
        let mut popup = Popup::new(Rc::new(move || clock.get()), cx);
        popup.attach(window, cx);
        popup
    });
    let heard = said.clone();
    cx.update(|_, cx| {
        cx.subscribe(&popup, move |_, a: &PopupEvent, _| {
            heard.borrow_mut().push(*a)
        })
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
pub(super) struct Node {
    pub(super) id: String,
    pub(super) role: String,
    pub(super) label: String,
    pub(super) value: String,
    pub(super) does: Vec<String>,
    pub(super) focused: bool,
    /// Read out when it changes.
    pub(super) live: bool,
    pub(super) on: Option<bool>,
}

/// Without the marks around names, which nobody sees or hears.
pub(super) fn plain(text: &str) -> String {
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
    pub(super) fn nodes(&mut self) -> Vec<Node> {
        self.cx.run_until_parked();
        let json = self
            .cx
            .update(|window, _| window.debug_a11y_tree_json())
            .unwrap();
        let tree: Value = serde_json::from_str(&json).unwrap();
        let mut all = Vec::new();
        walk(&tree, tree["root"].as_str().unwrap(), &mut all);
        LIVE_MARKS.with_borrow(|marked| {
            for n in &mut all {
                let mark = marked
                    .iter()
                    .rfind(|(id, _)| name_of(&format!("{id:?}")) == n.id);
                n.live = mark.is_some_and(|(_, m)| *m == Some(Live::Polite));
            }
        });
        all
    }
    pub(super) fn node(&mut self, id: &str) -> Option<Node> {
        self.nodes().into_iter().find(|n| n.id == id)
    }
    pub(super) fn focused(&mut self) -> String {
        self.nodes()
            .into_iter()
            .find(|n| n.focused)
            .map(|n| n.id)
            .unwrap_or_default()
    }
    /// Where the control with the focus is.
    pub(super) fn focused_bounds(&mut self) -> Option<Bounds<Pixels>> {
        self.popup.update(self.cx, |p, _| {
            p.controls.focused_bounds().map(|(bounds, _)| bounds)
        })
    }
    pub(super) fn middle_bounds(&mut self) -> Bounds<Pixels> {
        self.popup.update(self.cx, |p, _| p.middle_scroll.bounds())
    }
    pub(super) fn view(&mut self, view: View) {
        self.popup.update_in(self.cx, |p, window, cx| {
            p.set_view(Arc::new(view), window, cx)
        });
        self.cx.run_until_parked();
    }
    pub(super) fn go(&mut self, page: Page) {
        self.popup
            .update_in(self.cx, |p, window, cx| p.go(page, window, cx));
        self.cx.run_until_parked();
    }
    pub(super) fn show(&mut self, shown: bool) {
        self.popup
            .update_in(self.cx, |p, window, cx| p.set_shown(shown, window, cx));
        self.cx.run_until_parked();
    }
    /// What the node says, or what is there if there is none.
    pub(super) fn says(&mut self, id: &str) -> String {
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
    pub(super) fn tab_to_new(&mut self, name: &str) {
        let start = format!("NamedInteger(\"{name}\", ");
        let id = self.nodes().into_iter().find(|n| n.id.starts_with(&start));
        let id = id.unwrap_or_else(|| panic!("no {name}")).id;
        self.tab_to(&id);
    }
    /// The page with a link can't be used in its first second.
    pub(super) fn read_it(&mut self) {
        self.cx
            .executor()
            .advance_clock(Duration::from_millis(1001));
        self.cx.run_until_parked();
    }
    pub(super) fn arrives(&mut self, device: u8, direction: Direction) {
        self.popup.update_in(self.cx, |p, _, cx| {
            p.clip_delivered(DeviceId([device; 32]), direction, cx);
        });
        self.cx.run_until_parked();
    }
    pub(super) fn lands(&mut self, device: u8) {
        self.popup.update_in(self.cx, |p, _, cx| {
            p.clip_received(DeviceId([device; 32]), cx);
        });
        self.cx.run_until_parked();
    }
    pub(super) fn opens(&mut self, link: &str) -> bool {
        let asks = self
            .popup
            .update_in(self.cx, |p, w, cx| p.opened_link(link.into(), w, cx));
        self.cx.run_until_parked();
        asks
    }
    pub(super) fn tab_to(&mut self, id: &str) {
        for _ in 0..30 {
            if self.focused() == id {
                return;
            }
            self.keys("tab");
        }
        panic!("Tab never gets to {id}");
    }
    /// Whatever just happened, the keyboard goes on from somewhere.
    pub(super) fn keyboard_lives(&mut self) {
        let at = self.focused();
        assert!(!at.is_empty() && at != "root", "nothing has the focus");
        self.said.take();
        self.keys("escape");
        assert_eq!(
            self.said.take(),
            [PopupEvent::Close],
            "with the focus on {at}"
        );
        self.keys("tab");
        assert_ne!(self.focused(), at, "Tab doesn't move");
        self.keys("cmd-,");
        assert_eq!(self.says("title"), "Settings");
    }
    /// Down and up again. GPUI's own helper leaves out the second, and buttons
    /// wait for it. The tests name the keys of a Mac.
    pub(super) fn keys(&mut self, keys: &'static str) {
        for key in keys.split(' ').map(here) {
            self.cx.simulate_keystrokes(key);
            let keystroke = Keystroke::parse(key).unwrap();
            self.cx.simulate_event(KeyUpEvent { keystroke });
        }
    }
    /// What the engine was asked since the last time.
    pub(super) fn asked(&self) -> Vec<Command> {
        self.engine.asked.take()
    }
    /// Tab from the top until it comes around.
    pub(super) fn tab_order(&mut self) -> Vec<String> {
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

/// The key that does the same on this system.
#[cfg(target_os = "macos")]
pub(super) fn here(key: &'static str) -> &'static str {
    key
}
#[cfg(not(target_os = "macos"))]
pub(super) fn here(key: &'static str) -> &'static str {
    match key {
        "cmd-," => "ctrl-,",
        "cmd-a" => "ctrl-a",
        "cmd-c" => "ctrl-c",
        "cmd-q" => "ctrl-q",
        "cmd-v" => "ctrl-v",
        "cmd-w" => "ctrl-w",
        "cmd-x" => "ctrl-x",
        "cmd-z" => "ctrl-z",
        "cmd-shift-z" => "ctrl-shift-z",
        "cmd-left" | "ctrl-a" => "home",
        "ctrl-e" => "end",
        "ctrl-k" => "ctrl-shift-delete",
        "cmd-backspace" => "ctrl-shift-backspace",
        "alt-backspace" => "ctrl-backspace",
        "alt-left" => "ctrl-left",
        "alt-right" => "ctrl-right",
        "alt-shift-left" => "ctrl-shift-left",
        "alt-shift-right" => "ctrl-shift-right",
        key => key,
    }
}
