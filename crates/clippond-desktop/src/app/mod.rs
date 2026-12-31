//! Ties the popup, its window, the icon and the engine together.
//!
//! Everything that happens becomes a [`Message`], and one task on the main
//! thread takes them in order. AppKit can call at any moment, even while GPUI is
//! updating something, so its callbacks do no more than send one. The task holds
//! no borrow of GPUI while it talks to AppKit, for the same reason. On Linux some of
//! them come from other threads.

mod ui;
mod updates;

use crate::{
    engine_host::{EngineEvent, EngineStopper, RunningEngine},
    field,
    options::{ClipboardChoice, Options},
    platform::{self, icon::MenuBarEvent, power},
    popup::{self, Backend, Popup, PopupEvent},
    quitting, system,
};
use clippond_core::api::Command;
use gpui::{App, AppContext, AsyncApp, Entity, Task};
use tokio::sync::{mpsc, oneshot};
use ui::Ui;

pub enum Message {
    MenuBar(MenuBarEvent),
    Engine(EngineEvent),
    Started(Result<RunningEngine, String>),
    /// Something in the popup changed, and perhaps its height.
    Changed,
    Popup(PopupEvent),
    LostFocus,
    /// Links that another app opened.
    Links(Vec<String>),
    /// A display came, went or changed.
    Displays,
    /// A new version takes over once this one has ended.
    Leave,
}

pub type Sender = mpsc::UnboundedSender<Message>;

pub fn run(
    o: Options,
    started: oneshot::Receiver<Result<RunningEngine, String>>,
    mut events: mpsc::UnboundedReceiver<EngineEvent>,
    stopper: EngineStopper,
) {
    let (tell, messages) = mpsc::unbounded_channel();
    let app = platform::application(&o).with_quit_mode(gpui::QuitMode::Explicit);
    let send = tell.clone();
    app.on_reopen(move |_| drop(send.send(Message::Engine(EngineEvent::Show))));
    let send = tell.clone();
    app.on_open_urls(move |urls| drop(send.send(Message::Links(urls))));
    if let Some(link) = o.link.clone() {
        let _ = tell.send(Message::Links(vec![link]));
    }
    app.run(move |cx| {
        // On macOS the event that says so is there only now.
        let at_login = system::launched_at_login(&o);
        // Every way to quit comes through here, macOS's own at logout as well.
        cx.on_app_quit(move |_| {
            quit(&stopper);
            std::future::ready(())
        })
        .detach();
        let send = tell.clone();
        cx.spawn(async move |_| {
            while let Some(n) = events.recv().await {
                let _ = send.send(Message::Engine(n));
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
        let ui = o.window.then(|| open(&o, tell, cx));
        // Without a window macOS would soon slow the whole process down, and what
        // was copied elsewhere would arrive late. The computer may still sleep.
        let awake = cx
            .background_executor()
            .prevent_app_nap("Syncing the clipboard");
        cx.spawn(async move |cx| {
            let ui = match ui {
                Some(opening) => opening.await,
                None => None,
            };
            listen(&o, at_login, ui, messages, cx).await;
            drop(awake);
        })
        .detach();
    });
}

fn open(o: &Options, tell: Sender, cx: &mut App) -> Task<Option<Ui>> {
    cx.bind_keys(popup::keys());
    cx.bind_keys(field::keys());
    let popup = make_popup(&tell, cx);
    let opening = platform::open(o, popup, tell.clone(), cx);
    cx.spawn(async |_| {
        let (icon, window) = opening.await?;
        Some(Ui::new(icon, window, tell))
    })
}

fn make_popup(tell: &Sender, cx: &mut App) -> Entity<Popup> {
    let popup = cx.new(|cx| Popup::new(popup::system_clock(), cx));
    let send = tell.clone();
    cx.subscribe(&popup, move |_, event: &PopupEvent, _| {
        drop(send.send(Message::Popup(*event)))
    })
    .detach();
    let send = tell.clone();
    cx.observe(&popup, move |_, _| drop(send.send(Message::Changed)))
        .detach();
    popup
}

/// Blocks the main thread, as macOS ends the app when this returns.
fn quit(stopper: &EngineStopper) {
    quitting::begin("the system");
    quitting::step("reaching the main thread");
    stopper.stop();
    quitting::finish()
}

async fn listen(
    o: &Options,
    at_login: bool,
    mut ui: Option<Ui>,
    mut messages: mpsc::UnboundedReceiver<Message>,
    cx: &mut AsyncApp,
) {
    while let Some(message) = messages.recv().await {
        match message {
            Message::Engine(EngineEvent::Stopped) => break,
            Message::Popup(PopupEvent::Quit)
            | Message::MenuBar(MenuBarEvent::Quit)
            | Message::Leave => {
                let update = matches!(message, Message::Leave);
                quitting::begin(if update { "an update" } else { "the user" });
                if let Some(s) = &mut ui {
                    s.hide(true, cx);
                }
                break;
            }
            Message::Started(Ok(r)) => {
                watch_power(o, &r);
                if let Some(s) = &mut ui {
                    s.started(o, at_login, r, cx).await;
                }
            }
            // The version before knows how to start. It comes back once we have gone.
            Message::Started(Err(_)) if updates::is_on_trial(o) => break,
            other => match (&mut ui, other) {
                (Some(s), Message::Started(Err(why))) => s.failed(why, at_login, cx).await,
                (Some(s), other) => s.take(other, cx).await,
                (None, Message::Started(Err(why))) => {
                    eprintln!("Clippond can't start. {why}");
                    std::process::exit(1);
                }
                (None, _) => {}
            },
        }
    }
    if let Some(s) = &ui {
        s.quits(cx);
    }
    cx.update(|cx| cx.quit());
}

/// How things stand with this computer, for the engine.
fn watch_power(o: &Options, r: &RunningEngine) {
    let (sleeps, wakes, battery) = (r.clone(), r.clone(), r.clone());
    // The computer waits for the first of these.
    power::on_sleep(
        move || sleeps.go_to_sleep(),
        move || wakes.send(Command::DidWake),
    );
    // Tests measure times, and those shouldn't depend on a charger.
    if o.clipboard == ClipboardChoice::Real {
        power::on_battery(move |on_battery| battery.send(Command::OnBattery { on_battery }));
    }
}
