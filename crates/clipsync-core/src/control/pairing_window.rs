//! One pairing window for everyone who wants it open.

use crate::{api::Command, engine::Engine, lock};
use std::sync::{Arc, Mutex};

/// Opens and closes the pairing window for everyone who wants it: the app's
/// own screen, and each `clipsync pair`. It opens for the first and closes
/// after the last, and they all show the same link and code.
///
/// The app must use this and never send `StopPairing` itself. It may send
/// `StartPairing` to replace a code that was entered wrongly too often.
#[derive(Clone)]
pub struct PairingWindow {
    engine: Engine,
    holders: Arc<Mutex<usize>>,
}

/// The window stays open until this is dropped.
pub struct WindowHold(PairingWindow);

impl PairingWindow {
    pub fn new(engine: Engine) -> Self {
        Self {
            engine,
            holders: Arc::default(),
        }
    }

    pub fn hold(&self) -> WindowHold {
        let mut holders = lock(&self.holders);
        let spent = {
            let view = self.engine.view();
            let view = view.borrow();
            view.pairing.as_ref().is_some_and(|p| p.code.is_none())
        };
        if *holders == 0 || spent {
            self.engine.send(Command::StartPairing);
        }
        *holders += 1;
        WindowHold(self.clone())
    }
}

impl Drop for WindowHold {
    fn drop(&mut self) {
        // Held while sending, so that a new holder's command comes after ours.
        let mut holders = lock(&self.0.holders);
        *holders -= 1;
        if *holders == 0 {
            self.0.engine.send(Command::StopPairing);
        }
    }
}
