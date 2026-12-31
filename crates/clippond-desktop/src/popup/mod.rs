//! Everything inside the popup. It knows the engine's `View` and what the user
//! did, and nothing about menu bars, windows or sockets. On Linux it has a window
//! only while it is open, so what may happen to a closed one takes none as well.
//!
//! This file has its state and what changes it. Each page has a file of its own,
//! with what the page does first and what it looks like after that. `render` puts
//! them together.

mod clips;
mod devices;
mod firewall;
mod first_copy;
mod join;
mod notices;
mod opened_link;
mod pairing;
mod remove;
mod render;
mod scroll;
mod settings;
mod shared;
#[cfg(test)]
mod tests;
mod updates;

pub use join::is_link;

use crate::{
    controls::Controls,
    field::{Field, FieldEvent},
    system::{AtLogin, System},
    updates::Updater,
    words::{self, Direction, computer, shortcut},
};
use clippond_clipboard::{Access, ByHand};
use clippond_core::{
    api::{Command, Device, Nearby, PairingAttempt, View},
    identity::DeviceId,
};
use clips::Fetch;
use gpui::{
    Context, Entity, EventEmitter, FocusHandle, Focusable, KeyBinding, Pixels, ScrollHandle,
    SharedString, Task, Window, actions, point, prelude::*, px,
};
use pairing::{LinkHold, Offer};
use std::{
    any::Any,
    collections::HashMap,
    path::PathBuf,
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
        KeyBinding::new(shortcut!("w"), Close, None),
        KeyBinding::new(shortcut!(","), OpenSettings, None),
        KeyBinding::new(shortcut!("q"), Quit, None),
    ]
}

const NAME_LABEL: &str = concat!("Name of this ", computer!());

/// "Last answered 3 minutes ago" grows old on its own.
const REFRESH_EVERY: Duration = Duration::from_secs(20);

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

/// What the icon in the bar is about.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// It is dimmed.
    pub paused: bool,
    /// It has a dot, because there is a new version.
    pub has_news: bool,
    pub words: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PopupEvent {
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
    OpenedLink(String),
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

pub struct Popup {
    engine: Engine,
    page: Page,
    /// Counts the pages, for buttons that must be pressed on the page they are on.
    page_number: u64,
    shown: bool,
    clock: Clock,
    refreshing: Option<Task<()>>,

    // Pairing from another device.
    pairing_hold: Option<Box<dyn Any>>,
    offer: Option<Offer>,
    /// Keeps the pairing window open for a link that was copied, because whoever
    /// sends it to the other computer leaves the popup for that.
    link_hold: Option<LinkHold>,
    /// Copy the next link that comes.
    copy_next_link: bool,
    /// Whether copying the link worked.
    link_copied: Option<bool>,
    /// What the system said when the offer came up. `None` if it couldn't tell.
    firewall_lets_in: Option<bool>,
    /// Whether copying the command that opens it worked.
    command_copied: Option<bool>,

    // Pairing from here.
    link: Entity<Field>,
    code: Entity<Field>,
    /// What is wrong with what was typed, before asking the engine.
    mistake: Option<&'static str>,
    /// A link that was opened while something else was going on.
    waiting_link: Option<String>,
    /// Whether the page with an opened link has been there long enough to be read.
    /// The task is what makes it so.
    link_readable: Result<(), Task<()>>,

    // The devices and their clips.
    /// The device whose details show.
    expanded: Option<DeviceId>,
    /// The device at which Tab stops.
    tab_row: Option<DeviceId>,
    fetch: Option<(DeviceId, Fetch)>,
    /// Devices that a clip has gone to or come from, for certain.
    first_clips: HashMap<DeviceId, Direction>,
    /// A clip from this device is complete, and isn't on the clipboard yet. The
    /// task gives up on it, and then there is none.
    received: Option<(DeviceId, Option<Task<()>>)>,
    /// Remove what the device added as well.
    and_introduced: bool,

    // Settings, here and of the system.
    name: Entity<Field>,
    /// As the system said when the page came up.
    at_login: AtLogin,
    /// Why it couldn't be changed.
    login_error: Option<&'static str>,
    licences: Option<PathBuf>,
    /// The user is allowing the clipboard in System Settings.
    waiting_for_access: Option<Task<()>>,

    /// None if this run has nothing to do with updates.
    updates: Option<Entity<Updater>>,

    // Focus, scrolling and height.
    controls: Controls,
    focus: FocusHandle,
    /// What had the focus when something was last scrolled into sight.
    revealed: Option<FocusHandle>,
    middle_scroll: ScrollHandle,
    nearby_scroll: ScrollHandle,
    height: Pixels,
    /// How high the screen lets it be.
    max_height: Pixels,
}

impl EventEmitter<PopupEvent> for Popup {}

impl Popup {
    pub fn new(clock: Clock, cx: &mut Context<Self>) -> Self {
        let mut field = |id, label, placeholder, secret| {
            cx.new(|cx| Field::new(id, label, placeholder, secret, cx))
        };
        let link = field("link", "Pairing link or address", "Link or address", true);
        let code = field("code", "Six-digit code", "Six-digit code", true);
        let name = field(
            "name",
            NAME_LABEL,
            concat!("The ", computer!(), "'s own name"),
            false,
        );
        cx.subscribe(&name, |me, _, e, cx| {
            if matches!(e, FieldEvent::Submitted) {
                me.save_name(cx);
            }
        })
        .detach();
        for field in [&link, &code] {
            cx.subscribe(field, |me, _, e, cx| match e {
                FieldEvent::Changed => {
                    me.mistake = None;
                    me.forget_attempt();
                    cx.notify();
                }
                FieldEvent::Submitted => me.join(cx),
                FieldEvent::Failed(why) => {
                    me.mistake = Some(why);
                    cx.notify();
                }
            })
            .detach();
        }
        Self {
            engine: Engine::Starting,
            page: Page::Home,
            page_number: 0,
            shown: false,
            clock,
            refreshing: None,
            pairing_hold: None,
            offer: None,
            link_hold: None,
            copy_next_link: false,
            link_copied: None,
            firewall_lets_in: Some(true),
            command_copied: None,
            link,
            code,
            mistake: None,
            waiting_link: None,
            link_readable: Ok(()),
            expanded: None,
            tab_row: None,
            fetch: None,
            first_clips: HashMap::new(),
            received: None,
            and_introduced: false,
            name,
            at_login: AtLogin::Off,
            licences: None,
            login_error: None,
            waiting_for_access: None,
            updates: None,
            controls: Controls::default(),
            focus: cx.focus_handle(),
            revealed: None,
            middle_scroll: ScrollHandle::new(),
            nearby_scroll: ScrollHandle::new(),
            height: px(0.),
            max_height: Pixels::MAX,
        }
    }

    /// Call once for each window that has the popup in it.
    pub fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).focus_handle(cx);
        cx.on_blur(&name, window, |me, _, cx| me.save_name(cx))
            .detach();
        // Without the focus somewhere, no key does anything.
        cx.on_focus_lost(window, |me, window, cx| {
            let gone = window.focused(cx);
            let instead = gone.and_then(|f| me.controls.next_dismiss(&f));
            window.focus(&instead.unwrap_or(me.focus.clone()), cx);
            // This runs at the end of a picture, and GPUI makes no other for it.
            window.defer(cx, |window, _| window.refresh());
        })
        .detach();
        window.focus(&self.first_focus(cx), cx);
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
        // What the link leads to shows only from now on.
        if let Page::OpenedLink(_) = &self.page {
            self.link_readable = Err(self.wait_until_read(cx));
        }
        self.update_offer(cx);
    }

    pub fn failed(&mut self, why: String, cx: &mut Context<Self>) {
        self.engine = Engine::Failed(why.into());
        cx.notify();
    }

    pub fn set_view<'w>(
        &mut self,
        new: Arc<View>,
        window: impl Into<Option<&'w mut Window>>,
        cx: &mut Context<Self>,
    ) {
        let before = (self.page.clone(), self.shows_offer());
        let Engine::Running { view, .. } = &mut self.engine else {
            return;
        };
        let old = std::mem::replace(view, new.clone());
        if matches!(new.attempt, Some(PairingAttempt::Paired { .. })) {
            self.send(Command::CancelPairing);
            for field in [&self.link, &self.code] {
                field.update(cx, Field::clear);
            }
        }
        for d in &old.devices {
            if !new.devices.iter().any(|n| n.id == d.id) {
                self.first_clips.remove(&d.id);
            }
        }
        if let Some(device) = newly_paired(&old, &new) {
            let joining =
                before.1 || matches!(self.page, Page::Join(_)) || self.link_hold.is_some();
            self.link_hold = None;
            // A question stays until it is answered. The notice says the rest.
            let asking = matches!(self.page, Page::OpenedLink(_) | Page::Remove(_));
            if (joining || !self.shown) && !asking {
                self.page = Page::Paired(device);
            }
        }
        // Whatever this was about has gone.
        if let Page::Paired(id) | Page::Remove(id) = &self.page
            && !new.devices.iter().any(|d| d.id == *id)
        {
            self.page = match self.waiting_link.take() {
                Some(link) => Page::OpenedLink(link),
                None => Page::Home,
            };
        }
        self.update_fetch(&new);
        self.dismiss_seen_notices(&new);
        if new.clipboard == Access::Allowed {
            self.stop_waiting_for_access();
        }
        if old.name != new.name && self.page == Page::Settings {
            self.name.update(cx, |f, cx| f.show(&new.name, cx));
        }
        if before != (self.page.clone(), self.shows_offer()) {
            self.enter_page(window, cx);
        }
        self.update_offer(cx);
    }

    pub fn view(&self) -> Option<&Arc<View>> {
        match &self.engine {
            Engine::Running { view, .. } => Some(view),
            _ => None,
        }
    }

    /// What the menu bar icon shows, and what it says for itself.
    pub fn status(&self, cx: &Context<Self>) -> Status {
        let new = self.offered_version(cx);
        let (paused, words) = match &self.engine {
            Engine::Starting => (false, "Starting".into()),
            Engine::Failed(why) => (false, format!("Clippond can't start. {why}")),
            Engine::Running { view, .. } => (view.paused, words::icon(view, new.as_deref())),
        };
        Status {
            paused,
            has_news: new.is_some(),
            words,
        }
    }

    pub fn is_shown(&self) -> bool {
        self.shown
    }

    pub fn send(&self, command: Command) {
        if let Engine::Running { backend, .. } = &self.engine {
            backend.send(command);
        }
    }

    fn system(&self) -> Option<&Rc<dyn System>> {
        match &self.engine {
            Engine::Running { system, .. } => Some(system),
            _ => None,
        }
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
        cx.emit(PopupEvent::Close);
    }

    pub fn go<'w>(
        &mut self,
        page: Page,
        window: impl Into<Option<&'w mut Window>>,
        cx: &mut Context<Self>,
    ) {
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
            self.page = Page::OpenedLink(link);
        }
        self.enter_page(window, cx);
        self.update_offer(cx);
    }

    /// Another page starts at its top, or in its first field.
    fn enter_page<'w>(
        &mut self,
        window: impl Into<Option<&'w mut Window>>,
        cx: &mut Context<Self>,
    ) {
        for list in [&self.middle_scroll, &self.nearby_scroll] {
            list.set_offset(point(px(0.), px(0.)));
        }
        self.link_copied = None;
        self.expanded = None;
        self.and_introduced = false;
        self.login_error = None;
        self.fetch = None;
        self.page_number += 1;
        self.link_readable = match &self.page {
            Page::OpenedLink(_) => Err(self.wait_until_read(cx)),
            _ => Ok(()),
        };
        if let (Page::Settings | Page::Paired(_), Some(system)) = (&self.page, self.system()) {
            (self.at_login, self.licences) = (system.at_login(), system.licences());
        }
        if let (Page::Settings, Some(view)) = (&self.page, self.view().cloned()) {
            self.name.update(cx, |f, cx| f.show(&view.name, cx));
        }
        if let Some(window) = window.into() {
            window.focus(&self.first_focus(cx), cx);
        }
    }

    fn first_focus(&self, cx: &Context<Self>) -> FocusHandle {
        match &self.page {
            Page::Join(None) => self.link.read(cx).focus_handle(cx),
            Page::Join(Some(_)) => self.code.read(cx).focus_handle(cx),
            _ => self.focus.clone(),
        }
    }

    /// Call right before the window appears and right after it has gone.
    pub fn set_shown<'w>(
        &mut self,
        shown: bool,
        window: impl Into<Option<&'w mut Window>>,
        cx: &mut Context<Self>,
    ) {
        let window = window.into();
        self.shown = shown;
        self.with_updates(cx, |u, cx| u.popup_shown(shown, cx));
        self.refreshing = shown.then(|| {
            cx.spawn(async move |me, cx| {
                loop {
                    cx.background_executor().timer(REFRESH_EVERY).await;
                    if me.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            })
        });
        // Whoever left while entering something finds it as it was. And one has to
        // leave to copy something, and then wants to see what came of it.
        let entering = self.is_joining(cx);
        let stays = match &self.page {
            Page::Home => matches!(self.fetch, Some((_, Fetch::Pending { .. }))),
            Page::Paired(id) => !self.first_clips.contains_key(id),
            Page::OpenedLink(_) => true,
            _ => entering,
        };
        if shown {
            // The devices may have gone since anyone last looked.
            self.send(Command::Probe);
            let fields = [&self.link, &self.code];
            let in_one = |f: &Entity<Field>| {
                let focus = f.read(cx).focus_handle(cx);
                window.as_ref().is_some_and(|w| focus.is_focused(w))
            };
            // The row that says how it went stays open.
            let fetched = self.fetch.is_some();
            if !(fetched || entering && fields.into_iter().any(in_one)) {
                self.enter_page(window, cx);
            }
        } else if !stays {
            self.go(Page::Home, window, cx);
        }
        self.update_offer(cx);
    }

    /// Whether the first picture would lack something that is on its way.
    pub fn waits_for_offer(&self) -> bool {
        match &self.engine {
            Engine::Running { view, .. } => self.shows_offer() && view.pairing.is_none(),
            _ => false,
        }
    }

    pub fn height(&self) -> Pixels {
        self.height.min(self.max_height)
    }

    pub fn set_max_height(&mut self, max_height: Pixels) {
        self.max_height = max_height;
    }
}

/// The device that this view is the first to have, if the user paired it.
fn newly_paired(old: &View, new: &View) -> Option<DeviceId> {
    if let Some(PairingAttempt::Paired { device, .. }) = new.attempt {
        return Some(device);
    }
    let is_new = |d: &&Device| !old.devices.iter().any(|o| o.id == d.id);
    // One that another device brought along has a notice instead.
    let mut by_hand = new.devices.iter().filter(|d| d.introduced_by.is_none());
    by_hand.find(is_new).map(|d| d.id)
}
