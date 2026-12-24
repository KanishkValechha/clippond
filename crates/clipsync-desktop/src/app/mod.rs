//! Ties the popup, the menu bar icon, the panel and the engine together.
//!
//! Everything that happens becomes a [`Message`], and one task on the main
//! thread takes them in order. AppKit can call at any moment, even while GPUI is
//! updating something, so its callbacks do no more than send one. The task holds
//! no borrow of GPUI while it talks to AppKit, for the same reason.

mod fade;
mod open;
mod ui;

use crate::{
    engine_host::{EngineEvent, EngineStopper, RunningEngine},
    mac::{icon::MenuBarEvent, power},
    options::{ClipboardChoice, Options},
    popup::{Backend, PopupEvent},
    quitting, system,
};
use clipsync_core::api::Command;
use gpui::AsyncApp;
use open::open;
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
    /// This fade is over.
    Faded(u64),
    /// Links that another app opened.
    Links(Vec<String>),
    /// A display came, went or changed.
    Displays,
}

type Sender = mpsc::UnboundedSender<Message>;

pub fn run(
    o: Options,
    started: oneshot::Receiver<Result<RunningEngine, String>>,
    mut events: mpsc::UnboundedReceiver<EngineEvent>,
    stopper: EngineStopper,
) {
    let (tell, messages) = mpsc::unbounded_channel();
    let app = gpui_platform::application()
        // On macOS this means no icon in the Dock. Windows still open.
        .with_windowing(gpui::WindowingRequest::Headless)
        .with_quit_mode(gpui::QuitMode::Explicit);
    let send = tell.clone();
    app.on_reopen(move |_| drop(send.send(Message::Engine(EngineEvent::Show))));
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

/// Blocks the main thread, as macOS ends the app when this returns.
fn quit(stopper: &EngineStopper) {
    quitting::begin("macOS");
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
            Message::Popup(PopupEvent::Quit) | Message::MenuBar(MenuBarEvent::Quit) => {
                quitting::begin("the user");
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
            other => match (&mut ui, other) {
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
fn watch_power(o: &Options, r: &RunningEngine) {
    let (sleeps, wakes, battery) = (r.clone(), r.clone(), r.clone());
    // The Mac waits for the first of these.
    power::on_sleep(
        move || sleeps.go_to_sleep(),
        move || wakes.send(Command::DidWake),
    );
    // Tests measure times, and those shouldn't depend on a charger.
    if o.clipboard == ClipboardChoice::Real {
        power::on_battery(move |on_battery| battery.send(Command::OnBattery { on_battery }));
    }
}
