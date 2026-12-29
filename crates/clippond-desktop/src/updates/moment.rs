//! Whether this is a good moment for the app to go away for a second.

use clippond_core::api::{PairingAttempt, View};

/// So long nobody has copied anything, so nobody is about to paste it either.
const QUIET: u64 = 5 * 60_000;

/// What is going on.
#[derive(Clone, Copy, Debug, Default)]
pub struct Moment {
    /// A clip is on its way.
    pub busy: bool,
    pub popup_shown: bool,
    pub pairing: bool,
    /// When something was last copied, anywhere.
    pub last_copy_ms: Option<u64>,
    /// The clipboard holds something that goes when we do.
    pub holds_a_clip: bool,
}

/// Wayland asks us for a clip from elsewhere at each paste. macOS keeps a copy.
pub fn holds_a_clip(view: &View) -> bool {
    cfg!(target_os = "linux") && view.last.as_ref().is_some_and(|l| l.from.is_some())
}

impl Moment {
    pub fn new(view: &View, busy: bool, popup_shown: bool) -> Self {
        let last = view.last.as_ref();
        Self {
            busy,
            popup_shown,
            // How the last one went stays there until the next.
            pairing: view.pairing.is_some() || view.attempt == Some(PairingAttempt::Connecting),
            last_copy_ms: last.map(|l| l.at_ms),
            holds_a_clip: holds_a_clip(view),
        }
    }

    /// Whoever `asked` for it knows what they do. They only can't know what is on its
    /// way.
    pub fn is_good(&self, asked: bool, now: u64) -> bool {
        let quiet = self
            .last_copy_ms
            .is_none_or(|at| now.saturating_sub(at) >= QUIET);
        !self.busy && (asked || quiet && !self.pairing && !self.popup_shown && !self.holds_a_clip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_is_interrupted() {
        const NOW: u64 = 1_800_000_000_000;
        let calm = Moment {
            last_copy_ms: Some(NOW - QUIET),
            ..Default::default()
        };
        assert!(calm.is_good(false, NOW) && Moment::default().is_good(false, NOW));
        let disturbed: [fn(&mut Moment); 5] = [
            |m| m.busy = true,
            |m| m.popup_shown = true,
            |m| m.pairing = true,
            |m| m.last_copy_ms = Some(NOW - QUIET + 1),
            |m| m.holds_a_clip = true,
        ];
        for (i, disturb) in disturbed.iter().enumerate() {
            let mut m = calm;
            disturb(&mut m);
            assert!(!m.is_good(false, NOW), "{i}");
            // A transfer is never broken off, whoever asks.
            assert_eq!(m.is_good(true, NOW), i > 0, "{i}");
        }
    }
}
