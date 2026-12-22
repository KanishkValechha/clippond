//! Everything inside the popup. It knows the engine's `View` and what the user
//! did, and nothing about menu bars, windows or sockets.

use crate::{
    controls::{
        Controls, DISMISS, Icon, Kind, Press, Zone, button, heading, icon_button, live, row_button,
        said, state_mark, switch, text,
    },
    field::{Field, FieldEvent},
    qr::Qr,
    system::{AtLogin, Settings, System},
    theme::*,
    words::{self, Trouble, Way, quoted, sentence},
};
use clipsync_clipboard::{Access, ByHand, ClipId};
use clipsync_core::{
    api::{
        Command, Device, DeviceState, Nearby, Notice, NoticeKind, PairingAttempt, PairingOffer,
        View,
    },
    identity::DeviceId,
    net::{PathAddr, PathClass},
    pairing::PairLink,
};
use gpui::{
    AnyElement, Bounds, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, KeyBinding, Pixels, Role, ScrollHandle, SharedString, Task, Window, actions, div,
    point, prelude::*, px,
};
use std::{
    any::Any,
    collections::HashMap,
    net::IpAddr,
    rc::Rc,
    sync::Arc,
    time::{Duration, SystemTime},
};

actions!(
    popup,
    [
        NextControl,
        PreviousControl,
        NextDevice,
        PreviousDevice,
        Close,
        OpenSettings,
        Quit
    ]
);

pub fn keys() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("tab", NextControl, None),
        KeyBinding::new("shift-tab", PreviousControl, None),
        KeyBinding::new("down", NextDevice, Some("Devices")),
        KeyBinding::new("up", PreviousDevice, Some("Devices")),
        KeyBinding::new("escape", Close, None),
        KeyBinding::new("cmd-w", Close, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-q", Quit, None),
    ]
}

/// "Last answered 3 minutes ago" grows old on its own.
const AGEING: Duration = Duration::from_secs(20);

/// Before that, a click on "Pair" may have been meant for something else.
const READING: Duration = Duration::from_secs(1);
/// How long a new link is good for. The engine says it exactly a moment later.
const OFFER_MS: u64 = 120_000;
/// No timer is trusted for longer, as they stop while the Mac sleeps.
const LOOK_AGAIN: Duration = Duration::from_secs(5);
/// The clipboard has taken a clip by then, or it never does. The engine tells only
/// the other device when it fails.
const LANDING: Duration = Duration::from_secs(4);
/// Even a large image is here by then.
const FETCHING: Duration = Duration::from_secs(30);
/// How long the user may take in System Settings.
const ALLOWING: Duration = Duration::from_secs(300);

/// The engine, as far as the popup is concerned.
pub trait Backend {
    fn send(&self, command: Command);
    /// Keeps the pairing window open until the result is dropped.
    fn hold_pairing(&self) -> Box<dyn Any>;
}

/// Milliseconds since 1970.
pub type Clock = Rc<dyn Fn() -> u64>;

pub fn system_clock() -> Clock {
    Rc::new(|| {
        let since = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default();
        since.as_millis() as u64
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    Close,
    Quit,
}

#[derive(Clone, PartialEq)]
pub enum Page {
    /// The devices, or pairing if there are none.
    Home,
    Pair,
    /// Pair from here, with this computer or whatever the user enters.
    Join(Option<Nearby>),
    /// Somebody opened this pairing link. Any web page can do that, so it waits for
    /// the user.
    Asked(String),
    /// The first copy with a new device.
    Paired(DeviceId),
    Remove(DeviceId),
    Settings,
}

enum Engine {
    Starting,
    Failed(SharedString),
    Running {
        backend: Rc<dyn Backend>,
        by_hand: Arc<dyn ByHand>,
        system: Rc<dyn System>,
        view: Arc<View>,
    },
}

/// The pairing window, kept open for a link that was copied.
struct Lent {
    _hold: Box<dyn Any>,
    /// By the wall clock, which goes on while the Mac sleeps.
    until_ms: u64,
    _ends: Task<()>,
}

/// What came of "Get last clip".
enum Fetch {
    /// Gives up after a while.
    OnItsWay {
        _limit: Task<()>,
        /// What was here when it was asked for.
        before: Option<ClipId>,
    },
    Here,
    Failed(&'static str),
}

/// What is offered to the other device.
struct Offered {
    link: String,
    qr: Option<Qr>,
    /// Where this Mac can be reached, to be typed in elsewhere.
    address: Option<String>,
}

pub struct Popup {
    engine: Engine,
    page: Page,
    shown: bool,
    clock: Clock,
    ageing: Option<Task<()>>,
    hold: Option<Box<dyn Any>>,
    /// Keeps the pairing window open for a link that was copied, because whoever
    /// sends it to the other computer leaves the popup for that.
    lent: Option<Lent>,
    /// Copy the next link that comes.
    to_copy: bool,
    /// Whether copying the link worked.
    copied: Option<bool>,
    offered: Option<Offered>,
    link: Entity<Field>,
    code: Entity<Field>,
    name: Entity<Field>,
    /// As macOS said when the page came up.
    at_login: AtLogin,
    /// Why it couldn't be changed.
    login_error: Option<&'static str>,
    /// Devices that a clip has gone to or come from, for certain.
    arrived: HashMap<DeviceId, Way>,
    fetch: Option<(DeviceId, Fetch)>,
    /// A clip from this device is complete, and isn't on the clipboard yet. The
    /// task gives up on it, and then there is none.
    landing: Option<(DeviceId, Option<Task<()>>)>,
    /// A link that was opened while something else was going on.
    waiting_link: Option<String>,
    /// Whether the page with an opened link has been there long enough to be read.
    /// The task is what makes it so.
    ready: Result<(), Task<()>>,
    /// Counts the pages, for buttons that must be pressed on the page they are on.
    visit: u64,
    /// Remove what the device added as well.
    and_introduced: bool,
    /// The user is allowing the clipboard in System Settings.
    allowing: Option<Task<()>>,
    /// What is wrong with what was typed, before asking the engine.
    mistake: Option<&'static str>,
    /// The device whose details show.
    opened: Option<DeviceId>,
    /// The device at which Tab stops.
    row: Option<DeviceId>,
    controls: Controls,
    focus: FocusHandle,
    /// What had the focus when something was last scrolled into sight.
    revealed: Option<FocusHandle>,
    middle: ScrollHandle,
    computers: ScrollHandle,
    height: Pixels,
    /// How high the screen lets it be.
    room: Pixels,
}

impl EventEmitter<Ask> for Popup {}

impl Popup {
    pub fn new(clock: Clock, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut field = |id, label, placeholder, secret| {
            cx.new(|cx| Field::new(id, label, placeholder, secret, cx))
        };
        let link = field("link", "Pairing link or address", "Link or address", true);
        let code = field("code", "Six-digit code", "Six-digit code", true);
        let name = field("name", "Name of this Mac", "The Mac's own name", false);
        cx.subscribe(&name, |me, _, e, cx| {
            if matches!(e, FieldEvent::Submitted) {
                me.save_name(cx);
            }
        })
        .detach();
        let its_focus = name.read(cx).focus_handle(cx);
        cx.on_blur(&its_focus, window, |me, _, cx| me.save_name(cx))
            .detach();
        for field in [&link, &code] {
            cx.subscribe_in(field, window, |me, _, e, _, cx| match e {
                FieldEvent::Changed => {
                    me.mistake = None;
                    me.forget_attempt();
                    cx.notify();
                }
                FieldEvent::Submitted => me.join(cx),
                FieldEvent::Trouble(why) => {
                    me.mistake = Some(why);
                    cx.notify();
                }
            })
            .detach();
        }
        // Without the focus somewhere, no key does anything.
        cx.on_focus_lost(window, |me, window, cx| {
            let gone = window.focused(cx);
            let instead = gone.and_then(|f| me.controls.instead_of(&f));
            window.focus(&instead.unwrap_or(me.focus.clone()), cx);
            // This runs at the end of a picture, and GPUI makes no other for it.
            window.defer(cx, |window, _| window.refresh());
        })
        .detach();
        Self {
            engine: Engine::Starting,
            page: Page::Home,
            shown: false,
            clock,
            ageing: None,
            hold: None,
            lent: None,
            to_copy: false,
            copied: None,
            offered: None,
            link,
            code,
            name,
            at_login: AtLogin::Off,
            login_error: None,
            arrived: HashMap::new(),
            fetch: None,
            landing: None,
            waiting_link: None,
            ready: Ok(()),
            visit: 0,
            and_introduced: false,
            allowing: None,
            mistake: None,
            opened: None,
            row: None,
            controls: Controls::default(),
            focus: cx.focus_handle(),
            revealed: None,
            middle: ScrollHandle::new(),
            computers: ScrollHandle::new(),
            height: px(0.),
            room: Pixels::MAX,
        }
    }

    pub fn started(
        &mut self,
        backend: Rc<dyn Backend>,
        by_hand: Arc<dyn ByHand>,
        system: Rc<dyn System>,
        view: Arc<View>,
        cx: &mut Context<Self>,
    ) {
        for field in [&self.link, &self.code, &self.name] {
            field.update(cx, |f, _| f.use_clipboard(by_hand.clone()));
        }
        self.engine = Engine::Running {
            backend,
            by_hand,
            system,
            view,
        };
        self.settle(cx);
    }

    pub fn failed(&mut self, why: String, cx: &mut Context<Self>) {
        self.engine = Engine::Failed(why.into());
        cx.notify();
    }

    pub fn set_view(&mut self, new: Arc<View>, window: &mut Window, cx: &mut Context<Self>) {
        let before = (self.page.clone(), self.shows_offer());
        let Engine::Running { view, .. } = &mut self.engine else {
            return;
        };
        let old = std::mem::replace(view, new.clone());
        let is_new = |d: &&Device| !old.devices.iter().any(|o| o.id == d.id);
        // One that another device brought along has a notice instead.
        let mut by_hand = new.devices.iter().filter(|d| d.introduced_by.is_none());
        let paired = match &new.attempt {
            Some(PairingAttempt::Paired { device, .. }) => Some(*device),
            _ => by_hand.find(is_new).map(|d| d.id),
        };
        if matches!(new.attempt, Some(PairingAttempt::Paired { .. })) {
            self.send(Command::CancelPairing);
            for field in [&self.link, &self.code] {
                field.update(cx, Field::clear);
            }
        }
        for d in &old.devices {
            if !new.devices.iter().any(|n| n.id == d.id) {
                self.arrived.remove(&d.id);
            }
        }
        if let Some(device) = paired {
            let joining = before.1 || matches!(self.page, Page::Join(_)) || self.lent.is_some();
            self.lent = None;
            // A question stays until it is answered. The notice says the rest.
            let asking = matches!(self.page, Page::Asked(_) | Page::Remove(_));
            if (joining || !self.shown) && !asking {
                self.page = Page::Paired(device);
            }
        }
        // Whatever this was about has gone.
        if let Page::Paired(id) | Page::Remove(id) = &self.page
            && !new.devices.iter().any(|d| d.id == *id)
        {
            self.page = match self.waiting_link.take() {
                Some(link) => Page::Asked(link),
                None => Page::Home,
            };
        }
        self.look_at_fetch(&new);
        self.dismiss_known(&new);
        if new.clipboard == Access::Allowed {
            self.stop_allowing();
        }
        if old.name != new.name && self.page == Page::Settings {
            self.name.update(cx, |f, cx| f.show(&new.name, cx));
        }
        if before != (self.page.clone(), self.shows_offer()) {
            self.arrive(window, cx);
        }
        self.settle(cx);
    }

    /// Notices of what the user has just done or sees on this page already, and of
    /// devices that have gone since.
    fn dismiss_known(&self, view: &View) {
        for n in &view.notices {
            let known = match &n.kind {
                NoticeKind::DeviceRemoved { by: None, .. } => true,
                // It stands for others as well, and those may still be here.
                NoticeKind::DeviceAdded { .. } if n.others > 0 => false,
                NoticeKind::DeviceAdded { device, .. } => {
                    let here = view.devices.iter().any(|d| d.id == *device);
                    !here || matches!(&self.page, Page::Paired(id) if id == device)
                }
                _ => false,
            };
            if known {
                self.send(Command::DismissNotice { id: n.id });
            }
        }
    }

    pub fn view(&self) -> Option<&Arc<View>> {
        match &self.engine {
            Engine::Running { view, .. } => Some(view),
            _ => None,
        }
    }

    /// Whether the menu bar icon is dimmed, and what it says for itself.
    pub fn status(&self) -> (bool, String) {
        match &self.engine {
            Engine::Starting => (false, "Starting".into()),
            Engine::Failed(why) => (false, format!("Clip Sync can't start. {why}")),
            Engine::Running { view, .. } => (view.paused, words::icon(view)),
        }
    }

    pub fn send(&self, command: Command) {
        if let Engine::Running { backend, .. } = &self.engine {
            backend.send(command);
        }
    }

    /// Somebody opened this link in a browser or another app. That may be the doing
    /// of any web page, so it interrupts nothing and only ever asks. True if the
    /// popup should come up.
    pub fn opened_link(
        &mut self,
        link: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if link.parse::<PairLink>().is_err() {
            return false;
        }
        let attempt = self.view().is_some_and(|v| v.attempt.is_some());
        let free = match &self.page {
            // What came of "Get last clip" has to be seen first.
            Page::Home if self.fetch.is_some() => false,
            // The code is there to be typed in elsewhere.
            Page::Home => !(self.shown && self.shows_offer()),
            Page::Paired(_) => !self.shown,
            _ => false,
        };
        if free && !attempt {
            self.page = Page::Asked(link);
            self.arrive(window, cx);
            self.settle(cx);
        } else if !matches!(&self.page, Page::Asked(asked) if *asked == link) {
            self.waiting_link = Some(link);
        }
        true
    }

    /// The engine is certain of this.
    pub fn arrived(&mut self, device: DeviceId, way: Way, cx: &mut Context<Self>) {
        self.arrived.entry(device).or_insert(way);
        if way == Way::Here {
            // Also after it had been given up, as the engine tries again.
            self.landing.take_if(|(from, _)| *from == device);
            if let Some((_, fetch)) = self.fetch.as_mut().filter(|(from, _)| *from == device) {
                *fetch = Fetch::Here;
            }
        }
        cx.notify();
    }

    /// A clip from there is complete, which doesn't mean that anybody can paste it.
    pub fn landing(&mut self, device: DeviceId, cx: &mut Context<Self>) {
        let came_ms = (self.clock)();
        let limit = cx.spawn(async move |me, cx| {
            cx.background_executor().timer(LANDING).await;
            me.update(cx, |me, cx| {
                let last = me.view().and_then(|v| v.last.as_ref());
                // Then the user has copied something, and that was to win.
                let newer = last.is_some_and(|c| c.from.is_none() && c.at_ms > came_ms);
                me.landing = (!newer).then_some((device, None));
                if let Some((from, fetch @ Fetch::OnItsWay { .. })) = &mut me.fetch
                    && *from == device
                {
                    *fetch = Fetch::Failed(match newer {
                        true => "Something newer was copied here.",
                        false => "It came, but the clipboard here didn't take it. Try again.",
                    });
                }
                cx.notify();
            })
            .ok();
        });
        self.landing = Some((device, Some(limit)));
    }

    fn get_last_clip(&mut self, device: DeviceId, cx: &mut Context<Self>) {
        self.send(Command::GetLastClip { device });
        let limit = cx.spawn(async move |me, cx| {
            cx.background_executor().timer(FETCHING).await;
            me.update(cx, |me, cx| {
                me.fetch = Some((device, Fetch::Failed("It didn't come. Try again.")));
                cx.notify();
            })
            .ok();
        });
        let before = self.view().and_then(|v| v.last.as_ref()).map(|c| c.id);
        let on_its_way = Fetch::OnItsWay {
            _limit: limit,
            before,
        };
        self.fetch = Some((device, on_its_way));
        cx.notify();
    }

    /// Whether what was asked for can still come.
    fn look_at_fetch(&mut self, view: &View) {
        let Some((device, fetch)) = &mut self.fetch else {
            return;
        };
        let Fetch::OnItsWay { before, .. } = fetch else {
            return;
        };
        // It had the same, which then needn't be sent, or the user copied something.
        let last = view.last.as_ref();
        let other = last.is_some_and(|c| Some(c.id) != *before && c.from != Some(*device));
        let device = view.devices.iter().find(|d| d.id == *device);
        *fetch = match device {
            _ if view.paused => Fetch::Failed("It can't come while syncing is paused."),
            Some(d) if d.paused => Fetch::Failed("That device is paused."),
            Some(d) if !matches!(d.state, DeviceState::Connected | DeviceState::Checking) => {
                Fetch::Failed("The connection was lost. Try again later.")
            }
            _ if other => Fetch::Failed("This Mac has it already, or something newer."),
            _ => return,
        };
    }

    fn system(&self) -> Option<&Rc<dyn System>> {
        match &self.engine {
            Engine::Running { system, .. } => Some(system),
            _ => None,
        }
    }

    /// An empty name goes back to the Mac's own.
    fn save_name(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.view().filter(|_| self.page == Page::Settings) else {
            return;
        };
        let name = self.name.read(cx).text().trim().to_string();
        if name != view.name {
            let name = Some(name).filter(|n| !n.is_empty());
            self.send(Command::SetName { name });
        }
    }

    fn set_at_login(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(system) = self.system().cloned() else {
            return;
        };
        self.login_error = system.set_at_login(on).err();
        self.at_login = system.at_login();
        cx.notify();
    }

    fn open_settings(&self, page: Settings) {
        if let Some(system) = self.system() {
            system.open_settings(page);
        }
    }

    /// macOS lists an app only once it has asked for it. The popup closes as soon as
    /// System Settings comes up, so it goes on looking without it.
    fn allow_clipboard(&mut self, cx: &mut Context<Self>) {
        let Some(system) = self.system().cloned() else {
            return;
        };
        system.watch_clipboard(true);
        system.ask_for_clipboard();
        system.open_settings(Settings::Clipboard);
        self.allowing = Some(cx.spawn(async move |me, cx| {
            cx.background_executor().timer(ALLOWING).await;
            me.update(cx, |me, _| me.stop_allowing()).ok();
        }));
        cx.notify();
    }

    fn stop_allowing(&mut self) {
        if self.allowing.take().is_some()
            && let Some(system) = self.system()
        {
            system.watch_clipboard(false);
        }
    }

    /// `with_others` when it is about what the device has added.
    fn ask_to_remove(
        &mut self,
        device: DeviceId,
        with_others: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go(Page::Remove(device), window, cx);
        self.and_introduced = with_others;
    }

    /// Escape in the name field takes back what was typed there, and only then
    /// closes the popup.
    fn close(&mut self, window: &Window, cx: &mut Context<Self>) {
        let typing = self.name.read(cx).focus_handle(cx).is_focused(window);
        let old = self
            .view()
            .filter(|_| typing && self.page == Page::Settings);
        if let Some(old) = old.map(|v| v.name.clone())
            && self.name.read(cx).text() != old
        {
            self.name.update(cx, |f, cx| f.show(&old, cx));
            return cx.notify();
        }
        cx.emit(Ask::Close);
    }

    fn remove(&mut self, device: DeviceId, window: &mut Window, cx: &mut Context<Self>) {
        self.send(Command::RemoveDevice {
            device,
            and_introduced: self.and_introduced,
        });
        self.go(Page::Home, window, cx);
    }

    pub fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.save_name(cx);
        self.mistake = None;
        self.forget_attempt();
        self.page = match page {
            // Without devices, home is where pairing happens.
            Page::Pair if self.view().is_some_and(|v| v.devices.is_empty()) => Page::Home,
            page => page,
        };
        // Something is finished, so it is this one's turn.
        if self.page == Page::Home
            && let Some(link) = self.waiting_link.take()
        {
            self.page = Page::Asked(link);
        }
        self.arrive(window, cx);
        self.settle(cx);
    }

    /// Another page starts at its top, or in its first field.
    fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for list in [&self.middle, &self.computers] {
            list.set_offset(point(px(0.), px(0.)));
        }
        self.copied = None;
        self.opened = None;
        self.and_introduced = false;
        self.login_error = None;
        self.fetch = None;
        self.visit += 1;
        self.ready = match &self.page {
            Page::Asked(_) => Err(cx.spawn(async move |me, cx| {
                cx.background_executor().timer(READING).await;
                me.update(cx, |me, cx| {
                    me.ready = Ok(());
                    cx.notify();
                })
                .ok();
            })),
            _ => Ok(()),
        };
        if let (Page::Settings | Page::Paired(_), Some(system)) = (&self.page, self.system()) {
            self.at_login = system.at_login();
        }
        if let (Page::Settings, Some(view)) = (&self.page, self.view().cloned()) {
            self.name.update(cx, |f, cx| f.show(&view.name, cx));
        }
        let first = match &self.page {
            Page::Join(None) => self.link.read(cx).focus_handle(cx),
            Page::Join(Some(_)) => self.code.read(cx).focus_handle(cx),
            _ => self.focus.clone(),
        };
        window.focus(&first, cx);
    }

    /// Call right before the window appears and right after it has gone.
    pub fn set_shown(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = shown;
        self.ageing = shown.then(|| {
            cx.spawn(async move |me, cx| {
                loop {
                    cx.background_executor().timer(AGEING).await;
                    if me.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            })
        });
        // Whoever left while entering something finds it as it was. And one has to
        // leave to copy something, and then wants to see what came of it.
        let typed = |f: &Entity<Field>| !f.read(cx).text().trim().is_empty();
        let attempt = self.view().is_some_and(|v| v.attempt.is_some());
        let entering = matches!(self.page, Page::Join(_))
            && (attempt || typed(&self.link) || typed(&self.code));
        let on_its_way = matches!(self.fetch, Some((_, Fetch::OnItsWay { .. })));
        let stays = match &self.page {
            Page::Home => on_its_way,
            Page::Paired(id) => !self.arrived.contains_key(id),
            Page::Asked(_) => true,
            _ => entering,
        };
        if shown {
            // The devices may have gone since anyone last looked.
            self.send(Command::Probe);
            let fields = [&self.link, &self.code];
            let in_one = |f: &Entity<Field>| f.read(cx).focus_handle(cx).is_focused(window);
            // The row that says how it went stays open.
            let fetched = self.fetch.is_some();
            if !(fetched || entering && fields.into_iter().any(in_one)) {
                self.arrive(window, cx);
            }
        } else if !stays {
            self.go(Page::Home, window, cx);
        }
        self.settle(cx);
    }

    /// Whether the first picture would lack something that is on its way.
    pub fn incomplete(&self) -> bool {
        match &self.engine {
            Engine::Running { view, .. } => self.shows_offer() && view.pairing.is_none(),
            _ => false,
        }
    }

    #[cfg(test)]
    pub fn type_in(&self, link: &str, code: &str, cx: &mut Context<Self>) {
        self.link.update(cx, |f, cx| f.set_text(link, cx));
        self.code.update(cx, |f, cx| f.set_text(code, cx));
    }

    #[cfg(test)]
    pub fn focused_place(&self) -> Option<Bounds<Pixels>> {
        self.controls.placed().map(|(place, _)| place)
    }
    #[cfg(test)]
    pub fn middle_place(&self) -> Bounds<Pixels> {
        self.middle.bounds()
    }

    pub fn height(&self) -> Pixels {
        self.height.min(self.room)
    }

    pub fn set_room(&mut self, room: Pixels) {
        self.room = room;
    }

    fn shows_offer(&self) -> bool {
        let Some(view) = self.view() else {
            return false;
        };
        self.page == Page::Pair || (self.page == Page::Home && view.devices.is_empty())
    }

    /// The engine offers pairing only while someone can see the code.
    fn settle(&mut self, cx: &mut Context<Self>) {
        let wanted = self.shown && self.shows_offer();
        match &self.engine {
            Engine::Running { backend, .. } if wanted => {
                if self.hold.is_none() {
                    self.hold = Some(backend.hold_pairing());
                }
            }
            _ => self.hold = None,
        }
        let link = self
            .view()
            .and_then(|v| v.pairing.as_ref())
            .map(|p| p.link.clone());
        if self.offered.as_ref().map(|o| &o.link) != link.as_ref() {
            // What was copied is no longer good.
            self.copied = None;
            self.offered = link.map(|link| Offered {
                qr: Qr::new(&link),
                address: address(&link),
                link,
            });
            if std::mem::take(&mut self.to_copy) {
                self.copy_link(cx);
            }
        }
        cx.notify();
    }

    /// The link holds a secret, so it is copied as one: it isn't synced, and
    /// clipboard histories leave it out.
    fn copy_link(&mut self, cx: &mut Context<Self>) {
        let (Engine::Running { by_hand, view, .. }, Some(offered)) = (&self.engine, &self.offered)
        else {
            return;
        };
        let (by_hand, link) = (by_hand.clone(), offered.link.clone());
        let until = view.pairing.as_ref().map_or(0, |p| p.expires_at_ms);
        let copying = cx.background_spawn(async move { by_hand.copy(&link, true).is_ok() });
        cx.spawn(async move |me, cx| {
            let copied = copying.await;
            me.update(cx, |me, cx| {
                me.copied = Some(copied);
                match &mut me.lent {
                    Some(lent) if copied => lent.until_ms = until,
                    _ => me.lent = None,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The one on screen may have only seconds left. A new one has two minutes, and
    /// is there in a moment. The popup may be closed by then, and the link has to be
    /// good all the same, so the window is held from here on.
    fn ask_for_link(&mut self, cx: &mut Context<Self>) {
        let Engine::Running { backend, view, .. } = &self.engine else {
            return;
        };
        let spent = view.pairing.as_ref().is_some_and(|p| p.code.is_none());
        let hold = backend.hold_pairing();
        if !spent {
            // Otherwise holding it has brought a new one already.
            backend.send(Command::StartPairing);
        }
        self.to_copy = true;
        let ends = cx.spawn(async move |me, cx| {
            loop {
                cx.background_executor().timer(LOOK_AGAIN).await;
                let over = me.update(cx, |me, _| {
                    let now = (me.clock)();
                    let over = me.lent.as_ref().is_none_or(|l| l.until_ms <= now);
                    if over {
                        me.lent = None;
                    }
                    over
                });
                if over.unwrap_or(true) {
                    return;
                }
            }
        });
        self.lent = Some(Lent {
            _hold: hold,
            until_ms: (self.clock)() + OFFER_MS,
            _ends: ends,
        });
    }

    fn forget_attempt(&self) {
        if self.view().is_some_and(|v| v.attempt.is_some()) {
            self.send(Command::CancelPairing);
        }
    }

    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.view() else { return };
        let ids: Vec<_> = view.devices.iter().map(|d| d.id).collect();
        let focused = window.focused(cx);
        let at = ids
            .iter()
            .position(|id| focused.is_some() && self.controls.find(&row_id(*id)) == focused);
        let Some(at) = at else { return };
        let to = ids[at.saturating_add_signed(by).min(ids.len() - 1)];
        self.row = Some(to);
        if let Some(focus) = self.controls.find(&row_id(to)) {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn open_row(&mut self, id: DeviceId, cx: &mut Context<Self>) {
        self.row = Some(id);
        self.opened = (self.opened != Some(id)).then_some(id);
        // Whoever closes the row has read how it went.
        self.fetch
            .take_if(|(_, f)| !matches!(f, Fetch::OnItsWay { .. }));
        // It has grown, perhaps beyond what is in sight.
        self.revealed = None;
        cx.notify();
    }

    fn join(&mut self, cx: &mut Context<Self>) {
        let Page::Join(target) = &self.page else {
            return;
        };
        let link = self.link.read(cx).text().trim().to_string();
        let digits: String = self
            .code
            .read(cx)
            .text()
            .chars()
            .filter(|c| !matches!(c, ' ' | '-'))
            .collect();
        let is_code = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_digit());
        let command = match target {
            None if is_link(&link) => Ok(Command::PairWithLink { link }),
            None if link.is_empty() => Err("Enter a link or an address first."),
            _ if !is_code => Err("The code is the six digits on the other screen."),
            None => Ok(Command::PairWithCode {
                target: link,
                code: digits,
            }),
            Some(n) => Ok(Command::PairWithCode {
                target: n.key.clone(),
                code: digits,
            }),
        };
        match command {
            Ok(command) => self.send(command),
            Err(why) => self.mistake = Some(why),
        }
        cx.notify();
    }
}

/// One address is enough to type, and the one on this network comes first.
fn address(link: &str) -> Option<String> {
    let addrs = link.parse::<PairLink>().ok()?.addrs;
    let near = addrs.iter().find(|a| a.class == PathClass::Lan);
    near.or(addrs.first()).map(|a| a.addr.to_string())
}

/// Everywhere a link leads, and what is special about it. What is furthest away
/// comes first, as that is what gives a hostile one away.
fn addresses(link: &PairLink) -> Vec<(String, Option<&'static str>)> {
    let far = |a: &PathAddr| match a.addr.ip().to_canonical() {
        IpAddr::V4(ip) => {
            let vpn = ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64;
            match vpn {
                true => 1,
                false if ip.is_private() || ip.is_loopback() || ip.is_link_local() => 2,
                false => 0,
            }
        }
        IpAddr::V6(ip) => match ip.segments()[0] {
            // Tailscale's own range.
            0xfd7a if ip.segments()[1] == 0x115c => 1,
            _ if ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local() => 2,
            _ => 0,
        },
    };
    let mut all: Vec<_> = link.addrs.iter().map(|a| (far(a), a.addr)).collect();
    all.sort_by_key(|(far, _)| *far);
    let marks = [Some("on the internet"), Some("VPN"), None];
    let all = all.into_iter();
    all.map(|(far, a)| (a.to_string(), marks[far])).collect()
}

fn row_id(id: DeviceId) -> ElementId {
    ElementId::Name(id.to_text().into())
}

pub fn is_link(text: &str) -> bool {
    text.get(..9)
        .is_some_and(|s| s.eq_ignore_ascii_case("clipsync:"))
}

// What it looks like.
impl Popup {
    fn title(
        &self,
        // In the middle there may be a name, which can be long.
        (before, name, after): (&'static str, String, &'static str),
        back: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let asks = matches!(
            self.page,
            Page::Settings | Page::Paired(_) | Page::Remove(_) | Page::Asked(_)
        );
        div()
            .flex()
            .items_center()
            .gap(S1)
            .h(CONTROL)
            .when(back, |d| {
                d.child(
                    icon_button(self.controls.spot("back", cx), "Back", Icon::Back, t)
                        .ml(-S2)
                        .on_press(cx.listener(|me, _, w, cx| {
                            let from_pairing = matches!(me.page, Page::Join(_));
                            me.go(if from_pairing { Page::Pair } else { Page::Home }, w, cx);
                        })),
                )
            })
            .child(
                heading("title", sentence(format!("{before}{name}{after}")))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .child(div().flex_none().child(before))
                    .child(div().min_w_0().truncate().child(name))
                    .child(div().flex_none().child(after)),
            )
            // A question has two answers, and settings is not one of them.
            .when(!asks, |d| {
                let spot = self.controls.spot("settings", cx);
                d.child(
                    icon_button(spot, "Settings", Icon::Settings, t)
                        .aria_keyshortcuts("Command+Comma")
                        .mr(-S1)
                        .on_press(cx.listener(|me, _, w, cx| me.go(Page::Settings, w, cx))),
                )
            })
    }

    /// A panel for something the user should know, with what can be done about it.
    fn card(
        id: impl Into<ElementId>,
        icon: Option<(Icon, gpui::Hsla)>,
        words: String,
        actions: Vec<AnyElement>,
        t: &Theme,
    ) -> gpui::Div {
        div()
            .flex()
            .gap(S2)
            .p(S3)
            .rounded(CARD_RADIUS)
            .bg(t.fill())
            .children(icon.map(|(icon, colour)| icon.draw(colour)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(live(id, words.clone(), words))
                    .when(!actions.is_empty(), |d| {
                        d.child(div().mt(S3).flex().flex_wrap().gap(S2).children(actions))
                    }),
            )
    }

    /// Opens a page of System Settings.
    fn settings_button(
        &self,
        id: &'static str,
        page: Settings,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        button(self.controls.spot(id, cx), "Open Settings", Kind::Normal, t)
            .on_press(cx.listener(move |me, _, _, _| me.open_settings(page)))
            .into_any_element()
    }

    fn trouble(&self, what: Trouble, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let mut words = what.words();
        let actions = match what {
            Trouble::NetworkRefused => {
                vec![self.settings_button("fix-network", Settings::LocalNetwork, t, cx)]
            }
            Trouble::NoAccess if self.allowing.is_some() => {
                words = "Choose “Always Allow” for Clip Sync in System Settings. \
                         This goes away by itself.";
                vec![self.settings_button("fix-again", Settings::Clipboard, t, cx)]
            }
            Trouble::NoAccess => vec![
                button(
                    self.controls.spot("fix-access", cx),
                    "Allow…",
                    Kind::Normal,
                    t,
                )
                .on_press(cx.listener(|me, _, _, cx| me.allow_clipboard(cx)))
                .into_any_element(),
            ],
            Trouble::NoPort | Trouble::NoClipboard => vec![],
        };
        let icon = Some((Icon::Warning, t.waiting));
        Self::card(what.id(), icon, words.into(), actions, t)
    }

    fn troubles(&self, v: &View, t: &Theme, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        let all = Trouble::all(v).into_iter();
        all.map(|what| self.trouble(what, t, cx)).collect()
    }

    fn notice(&self, n: &Notice, v: &View, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let id = n.id;
        let mut actions = Vec::new();
        if let NoticeKind::DeviceAdded { device, .. } = n.kind
            // It couldn't take back the others.
            && n.others == 0
            && v.devices.iter().any(|d| d.id == device)
        {
            let undo = button(
                self.controls.spot(("undo", id), cx),
                "Undo",
                Kind::Normal,
                t,
            )
            .on_press(cx.listener(move |me, _, _, _| {
                me.send(Command::RemoveDevice {
                    device,
                    and_introduced: false,
                });
                me.send(Command::DismissNotice { id });
            }));
            actions.push(undo.into_any_element());
        }
        if let NoticeKind::DeviceAdded {
            by_id: Some(by), ..
        }
        | NoticeKind::DeviceRemoved {
            by_id: Some(by), ..
        } = &n.kind
            && let Some(by) = v.devices.iter().find(|d| d.id == *by)
        {
            let who = by.id;
            let remove = button(
                self.controls.spot(("remove-by", id), cx),
                sentence(format!("Remove {}…", quoted(&by.name))),
                Kind::Normal,
                t,
            )
            .on_press(cx.listener(move |me, _, w, cx| me.ask_to_remove(who, true, w, cx)));
            actions.push(remove.into_any_element());
        }
        let dismiss = icon_button(
            self.controls.spot((DISMISS, id), cx),
            "Dismiss",
            Icon::Close,
            t,
        )
        .size(px(20.))
        .mr(-S1)
        .on_press(cx.listener(move |me, _, _, _| me.send(Command::DismissNotice { id })));
        Self::card(("notice", id), None, words::notice(n), actions, t).child(dismiss)
    }

    fn notices(&self, v: &View, t: &Theme, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        // What the user removed here has gone from the list, which says enough.
        let own = |n: &&Notice| matches!(n.kind, NoticeKind::DeviceRemoved { by: None, .. });
        let others = v.notices.iter().filter(|n| !own(n));
        others.map(|n| self.notice(n, v, t, cx)).collect()
    }

    fn offer(&self, view: &View, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let code = view.pairing.as_ref().and_then(|p| p.code.clone());
        let spoken = match &code {
            Some(c) => format!(
                "QR code. Scan it with Clip Sync on your phone. On a computer, enter {} instead.",
                words::spelled(c)
            ),
            None => "QR code. Scan it with Clip Sync on your phone.".into(),
        };
        let picture = self.offered.as_ref().and_then(|o| o.qr.as_ref());
        let picture = picture.map(|qr| qr.draw(QR));
        let spent = view.pairing.is_some() && code.is_none();
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(S3)
            .child(
                div()
                    .id("qr")
                    .role(Role::Image)
                    .aria_label(spoken)
                    .size(px(QR))
                    .rounded(CARD_RADIUS)
                    .bg(gpui::white())
                    .children(picture),
            )
            .child(text("scan", "Scan with Clip Sync on your phone"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .w_full()
                    .pt(S3)
                    .border_t_1()
                    .border_color(t.line)
                    .when_some(code, |d, code| {
                        d.child(
                            text("code-caption", "Or enter this code on another computer")
                                .text_size(SMALL)
                                .text_color(t.quiet),
                        )
                        .child(
                            said("code-shown", words::grouped(&code), words::spelled(&code))
                                .text_size(CODE)
                                .line_height(px(38.))
                                .font_weight(FontWeight::MEDIUM)
                                .font_features(gpui::FontFeatures(Arc::new(vec![(
                                    "tnum".into(),
                                    1,
                                )]))),
                        )
                    })
                    .when(spent, |d| {
                        let words = "The code was entered wrongly three times.";
                        let spot = self.controls.spot("new-code", cx);
                        d.gap(S2).child(live("code-spent", words, words)).child(
                            button(spot, "Show a new code", Kind::Normal, t).on_press(cx.listener(
                                |me, _, _, cx| {
                                    // Holding it anew is what brings a new code.
                                    me.hold = None;
                                    me.settle(cx);
                                },
                            )),
                        )
                    }),
            )
            .children(self.offered.as_ref().map(|o| self.by_hand(o, t, cx)))
    }

    /// For two computers that don't find each other: the address to type in there,
    /// or the link to send there.
    fn by_hand(&self, o: &Offered, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let words = match (self.copied, &o.address) {
            (Some(true), _) => {
                let words = "Link copied. Paste it on the other computer within two minutes.";
                Some(live("copied", words, words).into_any_element())
            }
            (Some(false), _) => {
                let words = "The link couldn't be copied. Try again.";
                Some(live("copied", words, words).into_any_element())
            }
            (None, Some(address)) => {
                let words = format!("This Mac: {address}");
                Some(text("address", words).truncate().into_any_element())
            }
            (None, None) => None,
        };
        div()
            .flex()
            .items_center()
            .gap(S3)
            .w_full()
            .text_size(SMALL)
            .line_height(px(14.))
            .text_color(t.quiet)
            .child(div().flex_1().min_w_0().children(words))
            .child(
                button(self.controls.spot("copy", cx), "Copy link", Kind::Normal, t)
                    .on_press(cx.listener(|me, _, _, cx| me.ask_for_link(cx))),
            )
    }

    fn nearby(&self, view: &View, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        self.controls.enter(Zone::Nearby);
        let row = |n: &Nearby| {
            let target = n.clone();
            let spot = self.controls.spot(format!("nearby-{}", n.key), cx);
            row_button(
                spot,
                sentence(format!("Pair with {}, {}", quoted(&n.name), n.platform)),
                RADIUS,
                t,
            )
            .items_center()
            .bg(t.fill())
            .on_press(cx.listener(move |me, _, w, cx| {
                me.go(Page::Join(Some(target.clone())), w, cx);
            }))
            .child(div().flex_1().min_w_0().truncate().child(n.name.clone()))
            .child(
                div()
                    .max_w(px(96.))
                    .truncate()
                    .text_color(t.quiet)
                    .child(n.platform.clone()),
            )
            .child(Icon::Forward.draw(t.quiet))
        };
        let rows: Vec<_> = view.nearby.iter().map(row).collect();
        self.controls.enter(Zone::Middle);
        div()
            .flex()
            .flex_col()
            .gap(S2)
            .child(section("nearby-title", "Nearby computers", t))
            .child(match rows.is_empty() {
                true => text(
                    "nobody",
                    "None found. Open Clip Sync on the other computer.",
                )
                .text_color(t.quiet)
                .into_any_element(),
                false => div()
                    .id("nearby")
                    .role(Role::List)
                    .aria_label("Nearby computers")
                    .flex()
                    .flex_col()
                    .gap(S2)
                    .max_h(MAX_NEARBY)
                    .overflow_y_scroll()
                    .track_scroll(&self.computers)
                    .children(rows)
                    .into_any_element(),
            })
    }

    /// The page and what stays below it.
    fn join_page(
        &self,
        target: Option<&Nearby>,
        view: &View,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> (gpui::Div, gpui::Div) {
        let by_link = target.is_none() && is_link(self.link.read(cx).text().trim());
        let connecting = view.attempt == Some(PairingAttempt::Connecting);
        let wrong = self.mistake.or(match &view.attempt {
            Some(PairingAttempt::Failed { why }) => Some(words::pairing_error(*why)),
            _ => None,
        });
        let hint: SharedString = match target {
            Some(n) => sentence(format!("Enter the code shown on {}.", quoted(&n.name))).into(),
            None => "Paste the link from the other computer, or enter its address and code.".into(),
        };
        let field = |id: &'static str, field: &Entity<Field>| {
            let spot = self.controls.add(id, field.read(cx).focus_handle(cx));
            div().relative().child(field.clone()).child(spot.mark())
        };
        let link = target.is_none().then(|| field("link", &self.link));
        let code = (!by_link).then(|| field("code", &self.code));
        // Then it is no wonder that the other one can't be reached.
        let refused = Trouble::all(view).contains(&Trouble::NetworkRefused);
        let refused = refused.then(|| self.trouble(Trouble::NetworkRefused, t, cx));
        let page = div()
            .flex()
            .flex_col()
            .gap(S3)
            .child(text("hint", hint).text_color(t.quiet))
            .children(link)
            .children(code)
            .children(refused)
            .when_some(wrong, |d, why| {
                let icon = Some((Icon::Warning, t.bad));
                d.child(Self::card("wrong", icon, why.into(), vec![], t))
            });
        self.controls.enter(Zone::Fixed);
        let below = match connecting {
            true => div()
                .flex()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .child(live("connecting", "Connecting…", "Connecting…")),
                )
                .child(
                    button(self.controls.spot("cancel", cx), "Cancel", Kind::Normal, t).on_press(
                        cx.listener(|me, _, _, cx| {
                            me.forget_attempt();
                            cx.notify();
                        }),
                    ),
                ),
            false => div().child(
                button(self.controls.spot("pair", cx), "Pair", Kind::Main, t)
                    .w_full()
                    .on_press(cx.listener(|me, _, _, cx| me.join(cx))),
            ),
        };
        (page, below)
    }

    fn device(
        &self,
        d: &Device,
        view: &View,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let all = &view.devices;
        let (id, now) = (d.id, (self.clock)());
        let line = words::device_line(d, now);
        let state = words::state(d.state);
        let opened = self.opened == Some(id);
        // Where the arrows were last, or else the first one.
        let stop = self.row.filter(|r| all.iter().any(|d| d.id == *r));
        let spot = self.controls.spot(row_id(id), cx);
        let spot = spot.tab_stop(id == stop.unwrap_or(all[0].id));
        let mark = spot.mark();
        let row = row_button(
            spot,
            sentence(format!("{}, {state}. {line}", quoted(&d.name))),
            CARD_RADIUS,
            t,
        )
        .aria_expanded(opened)
        .on_press(cx.listener(move |me, _, _, cx| me.open_row(id, cx)))
        .child(div().pt(px(3.)).child(state_mark(d.state, t)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .gap(S2)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(d.name.clone()),
                        )
                        .child(div().flex_none().text_color(t.quiet).child(state))
                        .child(if opened { Icon::Down } else { Icon::Forward }.draw(t.quiet)),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(SMALL)
                        .text_color(t.quiet)
                        .child(line),
                ),
        );
        let detail = opened.then(|| {
            let fetch = self.fetch.as_ref().filter(|(of, _)| *of == id);
            let fetch = fetch.map(|(_, f)| f);
            let coming = matches!(fetch, Some(Fetch::OnItsWay { .. }));
            // Neither of the two may be paused, or nothing comes.
            let get = d.has_older_clip && d.state == DeviceState::Connected;
            let get = get && !view.paused && !d.paused && !coming;
            let fetched = fetch.map(|f| match f {
                Fetch::OnItsWay { .. } => "The last clip is on its way…",
                Fetch::Here => "The last clip is here now.",
                Fetch::Failed(why) => why,
            });
            let get = get.then(|| {
                let spot = self.controls.spot(format!("{}-get", id.to_text()), cx);
                button(spot, "Get last clip", Kind::Normal, t)
                    .on_press(cx.listener(move |me, _, _, cx| me.get_last_clip(id, cx)))
            });
            let spot = self.controls.spot(format!("{}-remove", id.to_text()), cx);
            let remove = button(spot, "Remove…", Kind::Normal, t)
                .on_press(cx.listener(move |me, _, w, cx| me.ask_to_remove(id, false, w, cx)));
            let lines = words::device_detail(d, all, now);
            let spoken: Vec<_> = lines.iter().map(|l| l.trim_end_matches('.')).collect();
            let shown = div()
                .flex()
                .flex_col()
                .gap(S1)
                .text_size(SMALL)
                .line_height(px(14.))
                .text_color(t.quiet)
                .children(lines.clone());
            div()
                .flex()
                .flex_col()
                .gap(S2)
                // In line with the name.
                .pl(S3 + px(12.) + S2)
                .pr(S3)
                .pt(S1)
                .pb(S3)
                .child(live(
                    format!("{}-detail", id.to_text()),
                    spoken.join(". ") + ".",
                    shown,
                ))
                .children(fetched.map(|words| {
                    let shown = div().text_size(SMALL).child(words);
                    live(format!("{}-fetch", id.to_text()), words, shown)
                }))
                .child(div().flex().gap(S2).children(get).child(remove))
        });
        div()
            .relative()
            .when(id != all[0].id, |r| r.border_t_1().border_color(t.line))
            .child(row)
            .children(detail)
            // All of it should be in sight, and not only the row.
            .child(mark)
    }

    fn devices(&self, view: &View, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let notices = self.notices(view, t, cx);
        let all = &view.devices;
        let rows: Vec<_> = all.iter().map(|d| self.device(d, view, t, cx)).collect();
        let last = view.last.as_ref().map(|c| {
            let what = words::clip_kind(c);
            let line = format!("{what} · {}", words::clip_status(c, view, true));
            let spoken = format!("{what} · {}", words::clip_status(c, view, false));
            // One line is enough to recognise it. While the popup is closed, no
            // screen reader should come across it either.
            let preview = c.preview.clone().filter(|_| self.shown);
            div()
                .flex()
                .flex_col()
                .gap(S1)
                .child(section("last-title", "Last copied", t))
                .when_some(preview, |d, p| d.child(text("last-text", p).truncate()))
                .child(live(
                    "last-status",
                    spoken,
                    div().text_size(SMALL).text_color(t.quiet).child(line),
                ))
        });
        let summary = words::summary(view);
        div()
            .flex()
            .flex_col()
            .gap(S4)
            .child(live(
                "summary",
                summary.clone(),
                div().text_color(t.quiet).child(summary),
            ))
            .children(notices)
            .child(
                div()
                    .id("devices")
                    .role(Role::List)
                    .aria_label("Devices")
                    .key_context("Devices")
                    .on_action(cx.listener(|me, _: &NextDevice, w, cx| me.step(1, w, cx)))
                    .on_action(cx.listener(|me, _: &PreviousDevice, w, cx| me.step(-1, w, cx)))
                    .rounded(CARD_RADIUS)
                    .bg(t.fill())
                    .children(rows),
            )
            .children(last)
    }

    fn below_devices(&self, view: &View, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let paused = view.paused;
        div()
            .flex()
            .items_center()
            .child(
                button(
                    self.controls.spot("add", cx),
                    "Pair another device",
                    Kind::Normal,
                    t,
                )
                .on_press(cx.listener(|me, _, w, cx| me.go(Page::Pair, w, cx))),
            )
            .child(div().flex_1())
            // The switch says this itself.
            .child(div().mr(S2).text_color(t.quiet).child("Sync"))
            .child(
                switch(self.controls.spot("sync", cx), "Sync", !paused, t).on_press(
                    cx.listener(move |me, _, _, _| me.send(Command::SetPaused { paused: !paused })),
                ),
            )
    }

    fn quit(&self, words: &'static str, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        div().child(
            button(self.controls.spot("quit", cx), words, Kind::Normal, t)
                .w_full()
                .on_press(cx.listener(|_, _, _, cx| cx.emit(Ask::Quit))),
        )
    }

    /// A switch with its name, and with what macOS still wants for it.
    fn at_login(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let on = matches!(self.at_login, AtLogin::On | AtLogin::NeedsApproval);
        let blocked = matches!(self.at_login, AtLogin::Unavailable(_));
        let more = match (self.login_error, self.at_login) {
            (Some(why), _) | (None, AtLogin::Unavailable(why)) => Some(why),
            (None, AtLogin::NeedsApproval) => Some("macOS wants you to allow it first."),
            _ => None,
        };
        let words = "Open at login";
        let control = (!blocked).then(|| {
            switch(self.controls.spot("at-login", cx), words, on, t)
                .on_press(cx.listener(move |me, _, _, cx| me.set_at_login(!on, cx)))
        });
        let approve = (self.at_login == AtLogin::NeedsApproval)
            .then(|| self.settings_button("approve", Settings::LoginItems, t, cx));
        div()
            .px(S3)
            .py(S2)
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_h(px(20.))
                    .child(div().flex_1().child(words))
                    .children(control),
            )
            .when_some(more, |d, more| {
                let shown = div().text_size(SMALL).text_color(t.quiet).child(more);
                d.child(live("login-note", more, shown))
            })
            .children(approve.map(|b| div().mt(S2).flex().child(b)))
    }

    fn settings(&self, view: &View, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let spot = self
            .controls
            .add("name", self.name.read(cx).focus_handle(cx));
        let name = div().relative().child(self.name.clone()).child(spot.mark());
        let at_login = self.at_login(t, cx);
        let port = view.port.map_or("none".into(), |p| p.to_string());
        let rows = [
            ("port", "Port", port),
            ("version", "Version", env!("CARGO_PKG_VERSION").into()),
        ];
        let rows = rows.into_iter().map(|(id, what, value)| {
            div()
                .id(id)
                .role(Role::Label)
                .aria_label(format!("{what}: {value}"))
                .aria_value(format!("{what}: {value}"))
                .flex()
                .gap(S3)
                .px(S3)
                .py(S2)
                .border_t_1()
                .border_color(t.line)
                .child(what)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_right()
                        .text_color(t.quiet)
                        .child(value),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap(S4)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(S1)
                    .child(section("name-title", "Name of this Mac", t))
                    .child(name),
            )
            .child(
                div()
                    .rounded(CARD_RADIUS)
                    .bg(t.fill())
                    .child(at_login)
                    .children(rows),
            )
    }

    /// Two buttons side by side: the way back, and the way on.
    fn choice(
        &self,
        // The ID says what it does, and the number of the page makes it new each
        // time. So a press that began before the page came is none.
        (id, words, kind): (&'static str, &'static str, Kind),
        t: &Theme,
        cx: &mut Context<Self>,
        go: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Div {
        let visit = self.visit;
        let cancel = button(
            self.controls.spot(("cancel", visit), cx),
            "Cancel",
            Kind::Normal,
            t,
        )
        .flex_1()
        .on_press(cx.listener(|me, _, w, cx| me.go(Page::Home, w, cx)));
        let go = button(self.controls.spot((id, visit), cx), words, kind, t)
            .flex_1()
            .on_press(cx.listener(move |me, _, w, cx| go(me, w, cx)));
        div().flex().gap(S2).child(cancel).child(go)
    }

    fn done(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        div().child(
            button(self.controls.spot("done", cx), "Done", Kind::Main, t)
                .w_full()
                .on_press(cx.listener(|me, _, w, cx| me.go(Page::Home, w, cx))),
        )
    }

    fn paired(
        &self,
        d: &Device,
        v: &View,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> (gpui::Div, gpui::Div) {
        // Once is enough, whatever is copied after that.
        let (icon, words) = match self.arrived.get(&d.id) {
            Some(way) => ((Icon::Done, t.good), words::it_works(d, *way)),
            None => {
                let not_taken = matches!(self.landing, Some((from, None)) if from == d.id);
                let words = words::first_clip(d, v, not_taken);
                ((Icon::Waiting, t.quiet), words)
            }
        };
        // Why something copied here went nowhere.
        let here = |n: &&Notice| {
            matches!(
                n.kind,
                NoticeKind::NotSent { .. } | NoticeKind::ClipboardFailed
            )
        };
        let not_sent = v.notices.iter().filter(here);
        let page = div()
            .flex()
            .flex_col()
            .gap(S3)
            .children(self.troubles(v, t, cx))
            .children(not_sent.map(|n| self.notice(n, v, t, cx)));
        let page = page.when(v.paused, |page| {
            let resume = button(self.controls.spot("resume", cx), "Resume", Kind::Normal, t)
                .on_press(cx.listener(|me, _, _, _| me.send(Command::SetPaused { paused: false })));
            let icon = Some((Icon::Warning, t.waiting));
            let words = "Syncing is paused, so nothing you copy goes anywhere.".into();
            let actions = vec![resume.into_any_element()];
            page.child(Self::card("paused", icon, words, actions, t))
        });
        let page = page
            .child(Self::card("first-clip", Some(icon), words, vec![], t))
            .child(
                div()
                    .rounded(CARD_RADIUS)
                    .bg(t.fill())
                    .child(self.at_login(t, cx)),
            );
        self.controls.enter(Zone::Fixed);
        (page, self.done(t, cx))
    }

    fn remove_page(
        &self,
        d: &Device,
        v: &View,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> (gpui::Div, gpui::Div) {
        let id = d.id;
        let added = v.devices.iter().filter(|o| d.introduced.contains(&o.id));
        let added: Vec<_> = added.map(|o| o.name.as_str()).collect();
        let and_introduced = self.and_introduced;
        let more = (!added.is_empty()).then(|| {
            let names = words::names(&added);
            let plain = names.trim_start_matches('\u{200e}');
            let label = sentence(format!("Also remove {plain}"));
            let spot = self.controls.spot("introduced", cx);
            let control =
                switch(spot, label, and_introduced, t).on_press(cx.listener(|me, _, _, cx| {
                    me.and_introduced = !me.and_introduced;
                    cx.notify();
                }));
            let what = div()
                .flex_1()
                .min_w_0()
                .child("Also remove what it added")
                .child(div().text_size(SMALL).text_color(t.quiet).child(names));
            div()
                .flex()
                .items_center()
                .gap(S3)
                .px(S3)
                .py(S2)
                .rounded(CARD_RADIUS)
                .bg(t.fill())
                .child(what)
                .child(control)
        });
        // They still trust it, and tell each other whom they trust.
        let back = (more.is_some() && !and_introduced).then(|| {
            let words = "What it added stays, and can bring it back.";
            live("comes-back", words, div().text_color(t.quiet).child(words))
        });
        let page = div()
            .flex()
            .flex_col()
            .gap(S3)
            .child(text(
                "remove-why",
                "It stops syncing with all your devices. To use it again, pair it again.",
            ))
            .children(more)
            .children(back);
        self.controls.enter(Zone::Fixed);
        let below = self.choice(
            ("remove-now", "Remove", Kind::Danger),
            t,
            cx,
            move |me, w, cx| {
                me.remove(id, w, cx);
            },
        );
        (page, below)
    }

    /// What a link leads to, before anything is done with it.
    fn asked(
        &self,
        link: &str,
        v: &View,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> (gpui::Div, gpui::Div) {
        let Ok(leads) = link.parse::<PairLink>() else {
            return (div(), self.done(t, cx));
        };
        let known = v.devices.iter().find(|d| d.id == leads.key);
        let nothing_new = match known {
            _ if leads.key == v.me => Some("That link belongs to this Mac.".to_string()),
            Some(d) => {
                let name = quoted(&d.name);
                Some(sentence(format!("This Mac and {name} are paired already.")))
            }
            None => None,
        };
        if let Some(words) = nothing_new {
            let page = div().child(live("asked", words.clone(), words));
            self.controls.enter(Zone::Fixed);
            return (page, self.done(t, cx));
        }
        let words = "Somebody opened a pairing link. Go on only if it comes from a device of \
                     yours. The two will share what you copy.";
        let rows = addresses(&leads).into_iter().enumerate();
        let rows = rows.map(|(i, (address, mark))| {
            let far = mark == Some("on the internet");
            let spoken = match mark {
                Some(mark) => format!("{address}, {mark}"),
                None => address.clone(),
            };
            div()
                .id(("address", i))
                .role(Role::Label)
                .aria_label(spoken.clone())
                .aria_value(spoken)
                .flex()
                .items_center()
                .gap(S2)
                .px(S3)
                .py(S2)
                .when(i > 0, |r| r.border_t_1().border_color(t.line))
                .when(far, |r| r.child(Icon::Warning.draw(t.waiting)))
                .child(div().flex_1().min_w_0().truncate().child(address))
                .children(mark.map(|m| div().flex_none().text_color(t.quiet).child(m)))
        });
        let page = div()
            .flex()
            .flex_col()
            .gap(S3)
            .child(live("asked", words, words))
            .child(section("leads-to", "It leads to", t))
            .child(div().rounded(CARD_RADIUS).bg(t.fill()).children(rows));
        self.controls.enter(Zone::Fixed);
        let link = link.to_string();
        let ready = self.ready.is_ok();
        let (words, kind) = match ready {
            true => ("Pair", Kind::Main),
            false => ("Pair, in a moment", Kind::NotYet),
        };
        let below = self.choice(("pair-link", words, kind), t, cx, move |me, w, cx| {
            if me.ready.is_err() {
                return;
            }
            me.go(Page::Join(None), w, cx);
            me.link.update(cx, |f, cx| f.show(&link, cx));
            me.join(cx);
        });
        (page, below)
    }

    /// The title, what scrolls below it if the screen is too small, and what stays
    /// in reach at the bottom.
    fn page(&self, t: &Theme, cx: &mut Context<Self>) -> [Option<AnyElement>; 3] {
        let view = match &self.engine {
            Engine::Running { view, .. } => view.clone(),
            Engine::Failed(why) => {
                let title = self.title(("Clip Sync", String::new(), ""), false, t, cx);
                let words = format!("Clip Sync can't start. {why}");
                let icon = Some((Icon::Warning, t.bad));
                let note = Self::card("failed", icon, words, vec![], t);
                return parts(title, note, Some(self.quit("Quit", t, cx)));
            }
            // Nobody sees this one. It has GPUI load the fonts and draw the letters
            // that the first page needs, which takes tens of milliseconds.
            Engine::Starting if !self.shown => Arc::new(rehearsal()),
            Engine::Starting => {
                let title = self.title(("Clip Sync", String::new(), ""), false, t, cx);
                let words = div().child(live("starting", "Starting…", "Starting…"));
                return parts(title, words, None);
            }
        };
        let v = &*view;
        let paired = !v.devices.is_empty();
        let find = |id: &DeviceId| v.devices.iter().find(|d| d.id == *id);
        let name = |id: &DeviceId| find(id).map_or(String::new(), |d| quoted(&d.name));
        let only = |words| (words, String::new(), "");
        let title = match &self.page {
            Page::Home if paired => (only("Clip Sync"), false),
            Page::Home | Page::Pair => (only("Pair a device"), paired),
            Page::Join(_) => (only("Pair from this Mac"), true),
            Page::Asked(_) => (only("Pair with this device?"), false),
            Page::Paired(id) => (("Paired with ", name(id), ""), false),
            Page::Remove(id) => (("Remove ", name(id), "?"), false),
            Page::Settings => (only("Settings"), true),
        };
        let title = self.title(title.0, title.1, t, cx);
        self.controls.enter(Zone::Middle);
        let page = div().flex().flex_col().gap(S3);
        let (middle, below) = match &self.page {
            Page::Home if paired => {
                let page = page.children(self.troubles(v, t, cx));
                let page = page.child(self.devices(v, t, cx));
                self.controls.enter(Zone::Fixed);
                (page, self.below_devices(v, t, cx))
            }
            Page::Home | Page::Pair => {
                let page = page.children(self.troubles(v, t, cx));
                // Such as that another device has removed this one.
                let notices = (!paired).then(|| self.notices(v, t, cx));
                let page = page.children(notices.into_iter().flatten());
                let page = page.child(self.offer(v, t, cx));
                // Nobody can be found then, and that is no news about them.
                let refused = Trouble::all(v).contains(&Trouble::NetworkRefused);
                let nearby = (!refused).then(|| self.nearby(v, t, cx));
                let page = page.children(nearby);
                self.controls.enter(Zone::Fixed);
                let enter = self.controls.spot("enter", cx);
                let enter = button(enter, "Enter a link or code", Kind::Normal, t)
                    .w_full()
                    .on_press(cx.listener(|me, _, w, cx| me.go(Page::Join(None), w, cx)));
                (page, div().child(enter))
            }
            Page::Join(target) => self.join_page(target.as_ref(), v, t, cx),
            Page::Asked(link) => self.asked(link, v, t, cx),
            Page::Paired(id) => match find(id) {
                Some(d) => self.paired(d, v, t, cx),
                None => (page, div()),
            },
            Page::Remove(id) => match find(id) {
                Some(d) => self.remove_page(d, v, t, cx),
                None => (page, div()),
            },
            Page::Settings => {
                let page = self.settings(v, t, cx);
                self.controls.enter(Zone::Fixed);
                (page, self.quit("Quit Clip Sync", t, cx))
            }
        };
        parts(title, middle, Some(below))
    }

    /// Runs when everything has its place. Takes the height that all of it would
    /// like to have, and scrolls to what the keyboard has just moved to.
    fn placed(&mut self, parts: &[Bounds<Pixels>], window: &Window, cx: &mut Context<Self>) {
        let around = parts.iter().map(|b| b.size.height);
        let shown = self.middle.bounds();
        let all = self.middle.bounds_for_item(0).unwrap_or(shown);
        let height = around.sum::<Pixels>() - shown.size.height + all.size.height;
        let grown = self.height != height.ceil();
        self.height = height.ceil();
        if self.scroll_to_focus(window.focused(cx)) || grown {
            // What is asked for while a picture is being made would be ignored.
            let me = cx.entity();
            cx.defer(move |cx| me.update(cx, |_, cx| cx.notify()));
        }
    }

    /// Says whether it had to move anything.
    fn scroll_to_focus(&mut self, focus: Option<FocusHandle>) -> bool {
        if focus == self.revealed {
            return false;
        }
        self.revealed = focus;
        let mut moved = px(0.);
        if let Some((mut place, zone)) = self.controls.placed()
            && zone != Zone::Fixed
        {
            // With its ring.
            place = place.dilate(px(4.));
            if zone == Zone::Nearby {
                moved = reveal(&self.computers, place);
                place.origin.y += moved;
            }
            moved = moved.abs() + reveal(&self.middle, place).abs();
        }
        moved != px(0.)
    }
}

fn parts(
    title: impl IntoElement,
    middle: gpui::Div,
    below: Option<gpui::Div>,
) -> [Option<AnyElement>; 3] {
    [
        Some(title.into_any_element()),
        Some(middle.into_any_element()),
        below.map(IntoElement::into_any_element),
    ]
}

/// Scrolls just enough, and says by how much.
fn reveal(list: &ScrollHandle, place: Bounds<Pixels>) -> Pixels {
    let view = list.bounds();
    let by = if place.top() < view.top() || place.size.height > view.size.height {
        view.top() - place.top()
    } else if place.bottom() > view.bottom() {
        view.bottom() - place.bottom()
    } else {
        return px(0.);
    };
    let before = list.offset();
    let y = (before.y + by).clamp(-list.max_offset().y, px(0.));
    list.set_offset(point(before.x, y));
    y - before.y
}

fn rehearsal() -> View {
    View {
        me: DeviceId([0; 32]),
        name: String::new(),
        paused: false,
        clipboard: Access::Allowed,
        port: Some(0),
        network_refused: false,
        devices: vec![],
        last: None,
        pairing: Some(PairingOffer {
            link: String::new(),
            // Not a code. It has every digit that one can have.
            code: Some("0123456789".into()),
            expires_at_ms: 0,
        }),
        attempt: None,
        nearby: vec![],
        notices: vec![],
    }
}

fn section(id: &'static str, words: &'static str, t: &Theme) -> impl IntoElement + use<> {
    text(id, words)
        .text_size(SMALL)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.quiet)
}

impl Render for Popup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        self.controls.begin();
        let [title, middle, below] = self.page(&t, cx);
        let me = cx.entity().downgrade();
        div()
            .on_children_prepainted(move |all, window, cx| {
                me.update(cx, |me, cx| me.placed(&all, window, cx)).ok();
            })
            .id("popup")
            .role(Role::Group)
            .aria_label("Clip Sync")
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &NextControl, w, cx| w.focus_next(cx)))
            .on_action(cx.listener(|_, _: &PreviousControl, w, cx| w.focus_prev(cx)))
            .on_action(cx.listener(|me, _: &Close, w, cx| me.close(w, cx)))
            .on_action(cx.listener(|_, _: &Quit, _, cx| cx.emit(Ask::Quit)))
            .on_action(cx.listener(|me, _: &OpenSettings, w, cx| me.go(Page::Settings, w, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(t.window)
            .font_family(FONT)
            .text_size(BODY)
            .line_height(px(17.))
            .text_color(t.text)
            .child(div().flex_none().px(S4).pt(S4).pb(S3).children(title))
            .child(
                div()
                    .id("middle")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.middle)
                    .child(div().px(S4).pb(S4).children(middle)),
            )
            .children(below.map(|below| {
                div()
                    .flex_none()
                    .px(S4)
                    .pb(S4)
                    .child(div().pt(S3).border_t_1().border_color(t.line).child(below))
            }))
    }
}
