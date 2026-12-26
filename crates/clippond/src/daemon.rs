//! Clippond without a window.

use crate::{Failure, Outcome, options};
use clippond_clipboard::{Access, Clipboard, fake::FakeClipboard};
use clippond_core::{
    api::{Command, View},
    clock::SystemClock,
    control::{self, App, PairingWindow, ProfileLock},
    engine::{Config, Engine, Timings},
    net::{self, TcpNet},
};
use std::{io::Write, path::Path, sync::Arc, time::Duration};
use tokio::{
    signal::unix::{Signal, SignalKind, signal},
    time::timeout,
};

/// How long quitting may take before it stops being polite.
const GOODBYE: Duration = Duration::from_millis(800);

pub fn run(dir: &Path, o: options::Daemon) -> Outcome {
    let lock = ProfileLock::take(dir)
        .map_err(|e| Failure::new(format!("Can't use the folder {}: {e}", dir.display())))?
        .ok_or_else(|| Failure::new("Clippond is already running. See: clippond status"))?;
    // Enough to go on answering while a large image is being unpacked.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let done = runtime.block_on(serve(dir, o, &lock));
    // Whatever is still going has had its chance.
    runtime.shutdown_background();
    done
}

/// The signal for a closed terminal. None if whoever started us chose to have it
/// ignored, as `nohup` does.
fn hangups() -> std::io::Result<Option<Signal>> {
    // SAFETY: with no new action given this only fills in the old one, and
    // zeroes are a valid value for it.
    let ignored = unsafe {
        let mut old: libc::sigaction = std::mem::zeroed();
        libc::sigaction(libc::SIGHUP, std::ptr::null(), &mut old) == 0
            && old.sa_sigaction == libc::SIG_IGN
    };
    if ignored {
        Ok(None)
    } else {
        signal(SignalKind::hangup()).map(Some)
    }
}

#[cfg(target_os = "macos")]
fn system_clipboard(o: &options::Daemon) -> Outcome<Arc<dyn Clipboard>> {
    use clippond_clipboard::macos::{MacClipboard, Options, Pasteboard};
    let pasteboard = o
        .pasteboard
        .clone()
        .map_or(Pasteboard::General, Pasteboard::Named);
    let started = Options::new(pasteboard).and_then(|options| {
        MacClipboard::start(Options {
            every: o.clipboard_every,
            ..options
        })
    });
    let clipboard = started.map_err(|e| {
        let what = "Can't start clippond-clipboard-helper, which belongs beside this program";
        Failure::new(format!("{what}: {e}"))
    })?;
    Ok(Arc::new(clipboard))
}

#[cfg(target_os = "linux")]
fn system_clipboard(o: &options::Daemon) -> Outcome<Arc<dyn Clipboard>> {
    use clippond_clipboard::linux::{Display, LinuxClipboard, Options};
    let private = |socket: &String| Display::Private(socket.into());
    let display = o.pasteboard.as_ref().map_or(Display::User, private);
    let clipboard = LinuxClipboard::start(Options { display })
        .map_err(|e| Failure::new(format!("Can't use the clipboard: {e}")))?;
    // Nothing would ever change that, and nobody may be looking at the status.
    if let Access::Unsupported(why) = clipboard.access() {
        return Err(Failure::new(why));
    }
    Ok(Arc::new(clipboard))
}

async fn serve(dir: &Path, o: options::Daemon, lock: &ProfileLock) -> Outcome {
    net::allow_many_connections();
    // Before anything else, so that a signal during startup is not lost.
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut hangup = hangups()?;
    let hung_up = async {
        match &mut hangup {
            Some(s) => s.recv().await,
            None => std::future::pending().await,
        }
    };
    let wanted_port = o.port;
    let fake = o.fake_clipboard.then(FakeClipboard::new);
    let clipboard = match &fake {
        Some(f) => Arc::new(f.clone()),
        None => system_clipboard(&o)?,
    };
    let engine = Engine::start(config(dir, o, clipboard))
        .await
        .map_err(|e| {
            Failure::new(format!(
                "Can't start with the folder {}: {e}",
                dir.display()
            ))
        })?;
    let app = App {
        engine: engine.clone(),
        pairing: PairingWindow::new(engine.clone()),
        show: None,
        fake,
    };
    let _server = control::serve(lock, app)
        .map_err(|e| Failure::new(format!("Can't take requests from other commands: {e}")))?;
    announce(&engine, wanted_port);
    let mut done = Ok(());
    tokio::select! {
        () = engine.stopped() => return Ok(()),
        _ = terminate.recv() => {}
        _ = interrupt.recv() => {}
        _ = hung_up => {}
        why = desktop_gone(&engine) => done = Err(Failure::new(why)),
    }
    engine.send(Command::Shutdown);
    let _ = timeout(GOODBYE, engine.stopped()).await;
    done
}

/// Waits until the clipboard is gone for good, and says why. On a Mac it can always
/// come back.
async fn desktop_gone(engine: &Engine) -> String {
    let mut view = engine.view();
    let gone = |v: &Arc<View>| matches!(v.clipboard, Access::Unsupported(_));
    if cfg!(target_os = "linux")
        && let Ok(v) = view.wait_for(gone).await
        && let Access::Unsupported(why) = &v.clipboard
    {
        return why.clone();
    }
    std::future::pending().await
}

fn config(dir: &Path, o: options::Daemon, clipboard: Arc<dyn Clipboard>) -> Config {
    let platform = if cfg!(target_os = "macos") {
        "macOS"
    } else {
        "Linux"
    };
    Config {
        dir: dir.to_path_buf(),
        name: o.name,
        platform: platform.into(),
        listen: (o.bind, o.port).into(),
        advertise: Some(o.advertise).filter(|a| !a.is_empty()),
        extra_peers: o.peers,
        mdns: o.mdns,
        timings: Timings::default(),
        clipboard,
        net: Arc::new(TcpNet::default()),
        clock: Arc::new(SystemClock {
            skew_ms: o.clock_skew_ms,
        }),
        inline_clipboard: None,
    }
}

/// Says that it runs, and where. It runs just as well with nobody there to read this.
fn announce(engine: &Engine, wanted_port: u16) {
    let (name, port) = {
        let view = engine.view();
        let view = view.borrow();
        (view.name.clone(), view.port)
    };
    let hello = match port {
        Some(p) => format!("Clippond is running as {name} on port {p}."),
        None => format!("Clippond is running as {name}, but can't listen for connections."),
    };
    let _ = writeln!(std::io::stdout(), "{hello}");
    if wanted_port != 0 && port.is_some_and(|p| p != wanted_port) {
        let _ = writeln!(
            std::io::stderr(),
            "Another program is using port {wanted_port}. Paired devices will find the new one, \
             but a firewall may need to be told."
        );
    }
}
