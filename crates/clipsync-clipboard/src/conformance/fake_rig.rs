//! The rig for the fake clipboard.

use super::{Rig, suite::sizes};
use crate::*;

/// The pretend clipboard has to behave like the real ones, or tests against it
/// prove nothing.
pub struct FakeRig(pub fake::FakeClipboard);

impl FakeRig {
    pub fn new(access: Access) -> Self {
        let c = fake::FakeClipboard::new();
        c.set_access(access);
        Self(c)
    }
}

impl Rig for FakeRig {
    fn clipboard(&self) -> &dyn Clipboard {
        &self.0
    }
    fn copy_after(&mut self, gap: Duration, data: &ClipData, flags: Flags) {
        if !gap.is_zero() {
            self.0.user_copy(ClipData::default());
            std::thread::sleep(gap);
        }
        self.0.user_copy_with(data.clone(), flags);
    }
    fn promise(&mut self, after: Option<Duration>) {
        self.0.set_behaviour(fake::Behaviour {
            read_delay: after.unwrap_or_default(),
            never_answers: after.is_none(),
            ..Default::default()
        });
        self.0.user_copy(ClipData::text("promised"));
    }
    fn promise_and_die(&mut self) {
        self.0.user_copy(ClipData::text(""));
    }
    fn rewrite_next(&mut self, write: &mut dyn FnMut(&dyn Clipboard)) {
        let capitals = |d: &ClipData| ClipData::text(d.as_text().unwrap().to_uppercase());
        self.0.set_behaviour(fake::Behaviour {
            rewrite: Some(capitals),
            ..Default::default()
        });
        write(&self.0);
    }
    fn contents(&mut self) -> Vec<(Format, u64)> {
        sizes(&self.0.contents())
    }
    fn set_access(&mut self, access: Access) {
        self.0.set_access(access);
    }
}
