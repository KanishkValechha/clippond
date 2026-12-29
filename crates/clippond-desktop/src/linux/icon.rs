//! The icon in the bar, for desktops with a tray.
//!
//! It is a `StatusNotifierItem`, which a program offers over D-Bus and the bar
//! draws. There may be no bar, or it may start later or again, so nothing depends
//! on it: opening Clippond once more brings up the popup as well.

use super::{measure, picture, window::Anchor};
use crate::popup::Status;
use gpui::{App, Task};
use ksni::{Icon, MenuItem, ToolTip, Tray, TrayMethods, menu::StandardItem};
use std::rc::Rc;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

/// Longer than a click takes to get here, and shorter than from one to the next.
const CLICK: f64 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MenuBarEvent {
    /// The icon itself. `at` is when, in seconds since the computer started.
    Icon {
        at: f64,
        anchor: Option<Anchor>,
    },
    Pair,
    Pause,
    Settings,
    Quit,
}

/// Seconds since the computer started, with those it slept. `/proc` counts them too.
pub fn uptime() -> f64 {
    // SAFETY: it fills in the time it is given.
    let now = unsafe {
        let mut now: libc::timespec = std::mem::zeroed();
        libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now);
        now
    };
    now.tv_sec as f64 + now.tv_nsec as f64 / 1e9
}

/// The icon, as far as the app is concerned.
pub struct MenuBarIcon {
    changes: UnboundedSender<Change>,
    pressed: Rc<dyn Fn(MenuBarEvent)>,
    _offering: Task<()>,
}

type Change = Box<dyn FnOnce(&mut Item) + Send>;

impl MenuBarIcon {
    /// `pressed` is called on some other thread.
    pub(super) fn new(
        dark: bool,
        cx: &App,
        pressed: impl Fn(MenuBarEvent) + Clone + Send + 'static,
    ) -> Self {
        let (changes, mut todo) = unbounded_channel::<Change>();
        let item = Item {
            paused: false,
            has_news: false,
            dark,
            words: "Clippond".into(),
            pressed: Box::new(pressed.clone()),
        };
        let offering = cx.background_executor().spawn(async move {
            // It waits for a bar for as long as there is none. Only without D-Bus
            // can there never be one.
            let Ok(item) = item.assume_sni_available(true).spawn().await else {
                return;
            };
            measure::icon_offered();
            while let Some(change) = todo.recv().await {
                item.update(change).await;
            }
        });
        Self {
            changes,
            pressed: Rc::new(pressed),
            _offering: offering,
        }
    }

    pub fn update(&self, status: &Status) {
        let Status {
            paused,
            has_news,
            words,
        } = status.clone();
        self.change(move |item| {
            (item.paused, item.has_news, item.words) = (paused, has_news, words);
        });
    }

    pub(super) fn set_dark(&self, dark: bool) {
        self.change(move |item| item.dark = dark);
    }

    fn change(&self, change: impl FnOnce(&mut Item) + Send + 'static) {
        let _ = self.changes.send(Box::new(change));
    }

    /// What a click does.
    pub(super) fn press(&self) {
        (self.pressed)(clicked());
    }

    /// The bar doesn't say where the icon is. The popup has its own place.
    pub fn anchor(&self) -> Option<Anchor> {
        Some(Anchor)
    }
}

fn clicked() -> MenuBarEvent {
    MenuBarEvent::Icon {
        at: uptime() - CLICK,
        anchor: Some(Anchor),
    }
}

/// The icon, as far as the bar is concerned.
struct Item {
    paused: bool,
    has_news: bool,
    /// The bar is probably dark, because the desktop is.
    dark: bool,
    words: String,
    pressed: Box<dyn Fn(MenuBarEvent) + Send>,
}

impl Tray for Item {
    fn id(&self) -> String {
        super::APP_ID.into()
    }
    fn title(&self) -> String {
        "Clippond".into()
    }
    fn icon_pixmap(&self) -> Vec<Icon> {
        picture::draw(self.dark, self.paused, self.has_news)
    }
    fn tool_tip(&self) -> ToolTip {
        // Some bars show only the title. And the description may hold markup, which
        // the name of a device could then be taken for.
        ToolTip {
            title: self.words.clone(),
            ..Default::default()
        }
    }
    fn activate(&mut self, _: i32, _: i32, _: Option<String>) {
        (self.pressed)(clicked());
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        let entry = |label: &str, event| {
            MenuItem::from(StandardItem {
                label: label.into(),
                activate: Box::new(move |item: &mut Self, _| (item.pressed)(event)),
                ..Default::default()
            })
        };
        let pause = if self.paused { "Resume" } else { "Pause" };
        vec![
            entry("Pair a Device…", MenuBarEvent::Pair),
            entry(pause, MenuBarEvent::Pause),
            entry("Settings…", MenuBarEvent::Settings),
            MenuItem::Separator,
            entry("Quit Clippond", MenuBarEvent::Quit),
        ]
    }
}
