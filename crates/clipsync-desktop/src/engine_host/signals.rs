//! Signals that ask the app to quit.

use tokio::signal::unix::{Signal, SignalKind, signal};

pub(super) struct QuitSignals([Option<Signal>; 3]);

impl QuitSignals {
    pub(super) fn listen() -> Self {
        let kinds = [
            SignalKind::terminate(),
            SignalKind::interrupt(),
            SignalKind::hangup(),
        ];
        Self(kinds.map(|kind| {
            if is_ignored(kind) {
                None
            } else {
                signal(kind).ok()
            }
        }))
    }

    pub(super) async fn next(&mut self) {
        let [a, b, c] = &mut self.0;
        tokio::select! {
            () = received(a) => {}
            () = received(b) => {}
            () = received(c) => {}
        }
    }
}

/// Whoever started us may have chosen so, as `nohup` does.
fn is_ignored(kind: SignalKind) -> bool {
    // SAFETY: with no new action given this only fills in the old one, and
    // zeroes are a valid value for it.
    unsafe {
        let mut old: libc::sigaction = std::mem::zeroed();
        libc::sigaction(kind.as_raw_value(), std::ptr::null(), &mut old) == 0
            && old.sa_sigaction == libc::SIG_IGN
    }
}

async fn received(signal: &mut Option<Signal>) {
    match signal {
        Some(signal) => {
            signal.recv().await;
        }
        None => std::future::pending().await,
    }
}
