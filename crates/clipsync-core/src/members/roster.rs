//! The list in use, kept together with the keys that TLS trusts.

use super::Members;
use crate::{lock, tls::Trust};
use std::{
    ops::Deref,
    sync::{Arc, Mutex},
};

/// The list in use, and the keys that TLS lets in because of it. They change
/// together, or a device could be let in after it was removed.
pub(crate) struct Roster {
    members: Mutex<Members>,
    trust: Arc<Trust>,
}

impl Roster {
    pub fn new(members: Members, trust: Arc<Trust>) -> Self {
        let r = Self {
            members: Mutex::new(members),
            trust,
        };
        r.change(|_| {});
        r
    }

    pub fn read(&self) -> impl Deref<Target = Members> {
        lock(&self.members)
    }

    pub fn change<T>(&self, f: impl FnOnce(&mut Members) -> T) -> T {
        let mut m = lock(&self.members);
        let done = f(&mut m);
        self.trust.set(m.active().map(|(id, _)| id));
        done
    }
}
