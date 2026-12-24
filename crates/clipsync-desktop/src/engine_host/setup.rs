//! What the engine needs to start: a clipboard and its configuration.

use super::RunningEngine;
use crate::options::{ClipboardChoice, Options};
use clipsync_clipboard::{
    ByHand, Clipboard,
    fake::FakeClipboard,
    macos::{self, MacClipboard, Pasteboard},
};
use clipsync_core::{
    clock::SystemClock,
    control::{PairingWindow, ProfileLock},
    engine::{Config, Engine, Timings},
    net::TcpNet,
};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::runtime::Handle;

pub(super) struct Setup {
    lock: ProfileLock,
    config: Config,
    clipboards: Clipboards,
    choice: ClipboardChoice,
}

impl Setup {
    /// Starts the clipboard. The error is for people to read, here and below.
    pub(super) fn new(dir: PathBuf, lock: ProfileLock, o: &Options) -> Result<Self, String> {
        let clipboards =
            clipboard(o).map_err(|e| format!("Its clipboard helper doesn't start: {e}."))?;
        Ok(Self {
            lock,
            config: config(dir, clipboards.engine.clone(), o),
            clipboards,
            choice: o.clipboard.clone(),
        })
    }

    pub(super) async fn start(self) -> Result<(ProfileLock, RunningEngine), String> {
        let folder = self.config.dir.clone();
        let engine = Engine::start(self.config)
            .await
            .map_err(|e| why_not(&e, &folder))?;
        let running = RunningEngine {
            pairing: PairingWindow::new(engine.clone()),
            engine,
            by_hand: self.clipboards.by_hand,
            fake: self.clipboards.fake,
            system: (self.choice, self.clipboards.mac),
            runtime: Handle::current(),
        };
        Ok((self.lock, running))
    }
}

/// One clipboard, for everyone who uses it.
struct Clipboards {
    engine: Arc<dyn Clipboard>,
    by_hand: Arc<dyn ByHand>,
    fake: Option<FakeClipboard>,
    mac: Option<Arc<MacClipboard>>,
}

fn clipboard(o: &Options) -> io::Result<Clipboards> {
    let pasteboard = match &o.clipboard {
        ClipboardChoice::Fake => {
            let fake = FakeClipboard::new();
            return Ok(Clipboards {
                engine: Arc::new(fake.clone()),
                by_hand: Arc::new(fake.clone()),
                fake: Some(fake),
                mac: None,
            });
        }
        ClipboardChoice::Private(name) => Pasteboard::Named(name.clone()),
        ClipboardChoice::Real => Pasteboard::General,
    };
    let options = macos::Options {
        every: o.clipboard_every,
        ..macos::Options::new(pasteboard)?
    };
    let real = Arc::new(MacClipboard::start(options)?);
    Ok(Clipboards {
        engine: real.clone(),
        by_hand: real.clone(),
        fake: None,
        mac: Some(real),
    })
}

fn config(dir: PathBuf, clipboard: Arc<dyn Clipboard>, o: &Options) -> Config {
    Config {
        dir,
        name: o.name.clone(),
        platform: "macOS".into(),
        listen: (o.bind, o.port).into(),
        advertise: Some(o.advertise.clone()).filter(|a| !a.is_empty()),
        extra_peers: o.peers.clone(),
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

/// Only the key is reported as invalid. Every other damaged file is replaced.
fn why_not(e: &io::Error, folder: &Path) -> String {
    match e.kind() {
        io::ErrorKind::InvalidData => format!(
            "The key of this Mac is damaged. It is the file device.key in {}. Put it back from \
             a backup, or delete it and pair your devices again.",
            folder.display()
        ),
        _ => format!("Its folder can't be used: {e}."),
    }
}
