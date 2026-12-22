//! Ties the popup, the menu bar icon, the panel and the engine together.
//!
//! Everything that happens becomes a [`Message`], and one task on the main
//! thread takes them in order. AppKit can call at any moment, even while GPUI is
//! updating something, so its callbacks do no more than send one. The task holds
//! no borrow of GPUI while it talks to AppKit, for the same reason.

use crate::{
    by_accessibility,
    engine::{News, Running, Stopper},
    field,
    mac::{
        colours,
        icon::{MenuBarIcon, Press, uptime},
        panel::{Anchor, Panel},
        power,
    },
    measure,
    options::{Options, Which},
    popup::{self, Ask, Backend, Page, Popup},
    quitting,
    system::{self, opens_by_itself},
    theme::{FADE_MS, WIDTH},
};
use clipsync_core::api::Command;
use gpui::{
    App, AsyncApp, Bounds, FutureExt, WindowAppearance, WindowBounds, WindowHandle, WindowKind,
    WindowOptions, prelude::*, px, size,
};
use objc2::MainThreadMarker;
use std::{cell::Cell, rc::Rc, time::Duration};
use tokio::sync::{mpsc, oneshot};

/// How long the popup may wait for the QR code before it opens without one. It
/// takes the engine about a millisecond.
const OFFER_LIMIT: Duration = Duration::from_millis(50);
/// Enough for a few pictures at 60 a second.
const REHEARSAL: Duration = Duration::from_millis(50);

pub enum Message {
    Press(Press),
    News(News),
    Started(Result<Running, String>),
    /// Something in the popup changed, and perhaps its height.
    Changed,
    Ask(Ask),
    LostFocus,
    /// This fade is over.
    Faded(u64),
    /// Links that another app opened.
    Links(Vec<String>),
    /// A display came, went or changed.
    Displays,
}

type Sender = mpsc::UnboundedSender<Message>;

struct Shell {
    icon: Rc<MenuBarIcon>,
    panel: Panel,
    popup: WindowHandle<Popup>,
    running: Option<Running>,
    shown: bool,
    /// When a click somewhere else closed it.
    lost_focus_at: f64,
    fades: Rc<Cell<u64>>,
    focus: bool,
    /// Not to be seen, for `--by-accessibility`.
    clear: bool,
    height: f64,
    /// What the icon says at the moment.
    status: (bool, String),
    tell: Sender,
}

/// A click on the icon while the popup is open takes the focus away first, which
/// closes it, and arrives here second. It must not open it again.
fn same_click(clicked_at: f64, lost_focus_at: f64) -> bool {
    lost_focus_at >= clicked_at
}

pub fn run(
    o: Options,
    started: oneshot::Receiver<Result<Running, String>>,
    mut news: mpsc::UnboundedReceiver<News>,
    stopper: Stopper,
) {
    let (tell, messages) = mpsc::unbounded_channel();
    let app = gpui_platform::application()
        // On macOS this means no icon in the Dock. Windows still open.
        .with_windowing(gpui::WindowingRequest::Headless)
        .with_quit_mode(gpui::QuitMode::Explicit);
    let send = tell.clone();
    app.on_reopen(move |_| drop(send.send(Message::News(News::Show))));
    let send = tell.clone();
    app.on_open_urls(move |urls| drop(send.send(Message::Links(urls))));
    app.run(move |cx| {
        // The event that says so is there only now.
        let at_login = system::launched_at_login();
        // Every way to quit comes through here, macOS's own at logout as well.
        cx.on_app_quit(move |_| {
            quit(&stopper);
            std::future::ready(())
        })
        .detach();
        let send = tell.clone();
        cx.spawn(async move |_| {
            while let Some(n) = news.recv().await {
                let _ = send.send(Message::News(n));
            }
        })
        .detach();
        let send = tell.clone();
        cx.spawn(async move |_| {
            if let Ok(r) = started.await {
                let _ = send.send(Message::Started(r));
            }
        })
        .detach();
        let shell = o.window.then(|| open(&o, tell, cx));
        // Without a window macOS would soon slow the whole process down, and what
        // was copied elsewhere would arrive late. The computer may still sleep.
        let awake = cx
            .background_executor()
            .prevent_app_nap("Syncing the clipboard");
        cx.spawn(async move |cx| {
            let shell = match shell {
                Some(opening) => opening.await,
                None => None,
            };
            listen(&o, at_login, shell, messages, cx).await;
            drop(awake);
        })
        .detach();
    });
}

/// Blocks the main thread, as macOS ends the app when this returns.
fn quit(stopper: &Stopper) {
    quitting::begin("macOS");
    quitting::step("reaching the main thread");
    stopper.stop();
    quitting::finish()
}

fn mtm() -> MainThreadMarker {
    MainThreadMarker::new().expect("GPUI runs on the main thread")
}

fn set_theme(cx: &mut App) {
    let dark = matches!(
        cx.window_appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    );
    cx.set_global(colours::theme(mtm(), dark));
    cx.refresh_windows();
}

/// The icon first, because that is what people wait for. Then the popup, hidden,
/// so that the first click finds fonts, shaders and layout done.
fn open(o: &Options, tell: Sender, cx: &mut App) -> gpui::Task<Option<Shell>> {
    let send = tell.clone();
    let icon = Rc::new(MenuBarIcon::new(mtm(), move |p| {
        drop(send.send(Message::Press(p)))
    }));
    let (focus, clear, measured) = (o.focus, o.by_accessibility, o.measure.is_some());
    cx.bind_keys(popup::keys());
    cx.bind_keys(field::keys());
    cx.spawn(async move |cx| {
        if measured {
            let icon = icon.clone();
            cx.spawn(async move |cx| measure::started(&icon, cx).await)
                .detach();
        }
        // Lets the run loop come around, which is when the icon appears.
        cx.background_executor()
            .timer(Duration::from_millis(1))
            .await;
        cx.update(set_theme);
        let send = tell.clone();
        let window = cx.update(|cx| {
            cx.open_window(hidden_window(), move |window, cx| {
                let popup = cx.new(|cx| Popup::new(popup::system_clock(), window, cx));
                let to = send.clone();
                cx.subscribe(&popup, move |_, ask: &Ask, _| {
                    drop(to.send(Message::Ask(*ask)))
                })
                .detach();
                let to = send.clone();
                cx.observe(&popup, move |_, _| drop(to.send(Message::Changed)))
                    .detach();
                popup.update(cx, |_, cx| {
                    cx.observe_window_activation(window, move |_, window, _| {
                        if !window.is_window_active() {
                            let _ = send.send(Message::LostFocus);
                        }
                    })
                    .detach();
                    cx.observe_window_appearance(window, |_, _, cx| cx.defer(set_theme))
                        .detach();
                });
                popup
            })
        });
        let popup = window.await.ok()?;
        let panel = popup.update(cx, |_, window, _| Panel::of(window)).ok()??;
        // The first picture that goes to the display takes much longer than the
        // others. So here is one that nobody can see.
        panel.show(panel.window.frame(), 0., false);
        cx.background_executor().timer(REHEARSAL).await;
        panel.hide();
        let changed = cx.clone();
        colours::on_change(move || {
            changed.spawn(async |cx| cx.update(set_theme)).detach();
        });
        let send = tell.clone();
        colours::on_displays_change(move || drop(send.send(Message::Displays)));
        if clear {
            let (icon, panel, send) = (icon.clone(), panel.clone(), tell.clone());
            let tell = move |m| drop(send.send(m));
            cx.spawn(async move |cx| by_accessibility::run(&icon, &panel, tell, cx).await)
                .detach();
        }
        Some(Shell {
            icon,
            panel,
            popup,
            running: None,
            shown: false,
            lost_focus_at: 0.,
            fades: Rc::default(),
            focus,
            clear,
            height: 0.,
            status: Default::default(),
            tell,
        })
    })
}

fn hidden_window() -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            size: size(WIDTH, px(480.)),
            ..Default::default()
        })),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        // It draws only when something changes, so there is nothing to save. The
        // limit would halve the frames of the fade.
        inactive_frame_interval: None,
        low_power_frame_interval: None,
        ..Default::default()
    }
}

async fn listen(
    o: &Options,
    at_login: bool,
    mut shell: Option<Shell>,
    mut messages: mpsc::UnboundedReceiver<Message>,
    cx: &mut AsyncApp,
) {
    while let Some(message) = messages.recv().await {
        match message {
            Message::News(News::Stopped) => break,
            Message::Ask(Ask::Quit) | Message::Press(Press::Quit) => {
                quitting::begin("the user");
                if let Some(s) = &mut shell {
                    s.hide(true, cx);
                }
                break;
            }
            Message::Started(Ok(r)) => {
                watch_power(o, &r);
                if let Some(s) = &mut shell {
                    s.started(o, at_login, r, cx).await;
                }
            }
            other => match (&mut shell, other) {
                (Some(s), Message::Started(Err(why))) => s.failed(why, at_login, cx).await,
                (Some(s), other) => s.take(other, cx).await,
                (None, Message::Started(Err(why))) => {
                    eprintln!("Clip Sync can't start. {why}");
                    std::process::exit(1);
                }
                (None, _) => {}
            },
        }
    }
    cx.update(|cx| cx.quit());
}

/// How things stand with the Mac, for the engine.
fn watch_power(o: &Options, r: &Running) {
    let (sleeps, wakes, battery) = (r.clone(), r.clone(), r.clone());
    // The Mac waits for the first of these.
    power::on_sleep(
        move || sleeps.go_to_sleep(),
        move || wakes.send(Command::DidWake),
    );
    // Tests measure times, and those shouldn't depend on a charger.
    if o.clipboard == Which::Real {
        power::on_battery(move |on_battery| battery.send(Command::OnBattery { on_battery }));
    }
}

impl Shell {
    async fn failed(&mut self, why: String, at_login: bool, cx: &mut AsyncApp) {
        let _ = self.popup.update(cx, |p, _, cx| p.failed(why, cx));
        self.update_icon(cx);
        if !at_login {
            self.show(self.icon.anchor(), cx).await;
        }
    }

    async fn started(&mut self, o: &Options, at_login: bool, r: Running, cx: &mut AsyncApp) {
        let mut views = r.view();
        let first = views.borrow_and_update().clone();
        let alone = first.devices.is_empty();
        let (backend, by_hand) = (Rc::new(r.clone()), r.by_hand.clone());
        let system = r.system();
        let _ = self.popup.update(cx, |p, _, cx| {
            p.started(backend, by_hand, system, first, cx)
        });
        self.running = Some(r);
        let popup = self.popup;
        cx.spawn(async move |cx| {
            while views.changed().await.is_ok() {
                let view = views.borrow_and_update().clone();
                let _ = popup.update(cx, |p, window, cx| p.set_view(view, window, cx));
            }
        })
        .detach();
        self.update_icon(cx);
        if let Some(file) = &o.measure {
            let (icon, panel, tell) = (self.icon.clone(), self.panel.clone(), self.tell.clone());
            let (file, times) = (file.clone(), (o.cycles, o.rest));
            cx.spawn(async move |cx| {
                measure::run(&icon, &panel, times, &file, cx).await;
                let _ = tell.send(Message::Ask(Ask::Quit));
            })
            .detach();
        } else if (opens_by_itself(at_login, alone) || o.open) && !o.by_accessibility {
            // Pairing is all there is to do yet. No one should have to find it.
            self.show(self.icon.anchor(), cx).await;
        }
    }

    async fn take(&mut self, message: Message, cx: &mut AsyncApp) {
        match message {
            Message::Press(Press::Icon { at, anchor }) => {
                if self.shown {
                    self.hide(false, cx);
                } else if !same_click(at, self.lost_focus_at) {
                    self.show(anchor, cx).await;
                }
            }
            Message::Press(Press::Pair) => self.go(Page::Pair, cx).await,
            Message::Press(Press::Settings) => self.go(Page::Settings, cx).await,
            Message::Press(Press::Pause) => {
                if let Some(r) = &self.running {
                    let paused = !r.view().borrow().paused;
                    r.send(Command::SetPaused { paused });
                }
            }
            Message::News(News::Arrived(device, way)) => {
                let _ = self.popup.update(cx, |p, _, cx| p.arrived(device, way, cx));
            }
            Message::News(News::Landing(device)) => {
                let _ = self.popup.update(cx, |p, _, cx| p.landing(device, cx));
            }
            Message::News(News::Show) if !self.shown => self.show(self.icon.anchor(), cx).await,
            Message::Links(urls) => {
                // Only one can be asked about.
                if let Some(link) = urls.into_iter().find(|u| popup::is_link(u)) {
                    let asks = self
                        .popup
                        .update(cx, |p, window, cx| p.opened_link(link, window, cx));
                    if asks.unwrap_or(false) && !self.shown {
                        self.show(self.icon.anchor(), cx).await;
                    }
                }
            }
            Message::Changed => {
                self.update_icon(cx);
                if self.shown && self.measure_content(cx) {
                    self.panel.set_height(self.height);
                }
            }
            Message::Ask(Ask::Close) => self.hide(true, cx),
            Message::LostFocus if self.shown => {
                self.lost_focus_at = uptime();
                self.hide(false, cx);
            }
            Message::Faded(turn) if turn == self.fades.get() => self.gone(cx),
            // The icon may be somewhere else now.
            Message::Displays => self.hide(true, cx),
            _ => {}
        }
    }

    async fn go(&mut self, page: Page, cx: &mut AsyncApp) {
        let _ = self
            .popup
            .update(cx, |p, window, cx| p.go(page, window, cx));
        if !self.shown {
            self.show(self.icon.anchor(), cx).await;
        }
    }

    async fn show(&mut self, anchor: Option<Anchor>, cx: &mut AsyncApp) {
        // Without an icon there is no place for it.
        let Some(anchor) = anchor else { return };
        measure::mark("heard of the press");
        self.shown = true;
        // Ends a fade that is under way.
        self.fades.set(self.fades.get() + 1);
        let _ = self.popup.update(cx, |p, window, cx| {
            p.set_room(px(anchor.room() as f32));
            p.set_shown(true, window, cx);
        });
        if let Some(r) = &self.running
            && self
                .popup
                .read_with(cx, |p, _| p.incomplete())
                .unwrap_or(false)
        {
            let mut views = r.view();
            let offered = views.wait_for(|v| v.pairing.is_some());
            let executor = cx.background_executor().clone();
            let view = match offered.with_timeout(OFFER_LIMIT, &executor).await {
                Ok(Ok(view)) => Some(view.clone()),
                _ => None,
            };
            if let Some(view) = view {
                let _ = self
                    .popup
                    .update(cx, |p, window, cx| p.set_view(view, window, cx));
            }
        }
        self.measure_content(cx);
        measure::mark("laid out");
        // All there at once, as a menu is.
        let alpha = if self.clear { 0. } else { 1. };
        self.panel
            .show(anchor.frame(self.height), alpha, self.focus);
        measure::mark("given to macOS");
        if measure::on() {
            let _ = self
                .popup
                .update(cx, |_, window, _| measure::draw_again(window, 6));
        }
    }

    /// `at_once` when it still has the keyboard: whatever is typed next belongs to
    /// the app behind it, and would be lost during the fade.
    fn hide(&mut self, at_once: bool, cx: &mut AsyncApp) {
        if !self.shown {
            return;
        }
        self.shown = false;
        let turn = self.fades.get() + 1;
        self.fades.set(turn);
        if at_once || self.clear || colours::reduce_motion() {
            return self.gone(cx);
        }
        let fade = Fade {
            panel: self.panel.clone(),
            turn,
            turns: self.fades.clone(),
            from: uptime(),
        };
        let _ = self.popup.update(cx, |_, window, _| fade.next(window));
        // Not up to the frames, because a covered window gets none.
        let tell = self.tell.clone();
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(FADE_MS))
                .await;
            let _ = tell.send(Message::Faded(turn));
        })
        .detach();
    }

    fn gone(&mut self, cx: &mut AsyncApp) {
        self.panel.hide();
        let _ = self
            .popup
            .update(cx, |p, window, cx| p.set_shown(false, window, cx));
        // Once more, or a screen reader would still find what was in it.
        self.measure_content(cx);
    }

    /// Lays the popup out as it is now. True if its height has changed.
    fn measure_content(&mut self, cx: &mut AsyncApp) -> bool {
        let _ = cx.update_window(self.popup.into(), |_, window, cx| window.draw(cx).clear(cx));
        let height = self
            .popup
            .read_with(cx, |p, _| p.height())
            .map_or(0., f32::from);
        std::mem::replace(&mut self.height, height.into()) != f64::from(height)
    }

    fn update_icon(&mut self, cx: &mut AsyncApp) {
        let status = self.popup.read_with(cx, |p, _| p.status());
        if let Ok(status) = status
            && status != self.status
        {
            self.icon.update(status.0, &status.1);
            self.status = status;
        }
    }
}

/// How much of the popup is still there.
fn opacity(since: Duration) -> f64 {
    1. - (since.as_secs_f64() * 1000. / FADE_MS as f64).min(1.)
}

/// One step for every frame of the display.
struct Fade {
    panel: Panel,
    /// Which one this is, and which is the latest. Opening again ends it.
    turn: u64,
    turns: Rc<Cell<u64>>,
    from: f64,
}

impl Fade {
    fn next(self, window: &gpui::Window) {
        window.on_next_frame(move |window, _| {
            if self.turn != self.turns.get() {
                return;
            }
            let alpha = opacity(Duration::from_secs_f64(uptime() - self.from));
            self.panel.set_alpha(alpha);
            if measure::on() {
                window.refresh();
            }
            if alpha > 0. {
                self.next(window);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_click_that_closed_it_does_not_open_it() {
        assert!(same_click(100.0, 100.02));
        // Closed by a click elsewhere, and then the icon.
        assert!(!same_click(100.5, 100.02));
        assert!(!same_click(100.5, 0.));
    }

    #[test]
    fn fades_out_within_its_time() {
        assert_eq!(opacity(Duration::ZERO), 1.);
        assert_eq!(opacity(Duration::from_millis(FADE_MS)), 0.);
        assert_eq!(opacity(Duration::from_secs(5)), 0.);
    }
}
