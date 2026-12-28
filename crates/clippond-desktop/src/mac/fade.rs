//! The popup fades out when it closes.

use super::{icon::uptime, measure, panel::Panel};
use std::{cell::Cell, rc::Rc, time::Duration};

/// How long it takes when the popup closes. It opens at once, as menus do.
pub(super) const FADE_MS: u64 = 120;

/// How much of the popup is still there.
fn opacity(since: Duration) -> f64 {
    1. - (since.as_secs_f64() * 1000. / FADE_MS as f64).min(1.)
}

/// One step for every frame of the display.
pub(super) struct Fade {
    pub(super) panel: Panel,
    /// Which one this is, and which is the latest. Opening again ends it.
    pub(super) turn: u64,
    pub(super) turns: Rc<Cell<u64>>,
    pub(super) from: f64,
}

impl Fade {
    pub(super) fn next(self, window: &gpui::Window) {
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
    fn fades_out_within_its_time() {
        assert_eq!(opacity(Duration::ZERO), 1.);
        assert_eq!(opacity(Duration::from_millis(FADE_MS)), 0.);
        assert_eq!(opacity(Duration::from_secs(5)), 0.);
    }
}
