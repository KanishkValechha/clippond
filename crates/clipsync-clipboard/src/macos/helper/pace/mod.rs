//! How long to wait before looking at the clipboard again. macOS doesn't say
//! when it changes, so somebody has to look.

use crate::Activity;
use objc2_core_graphics::{CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventType};
use std::time::Duration;

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// What the user's hands are doing. None of this needs a permission, and none
/// of it says which key was pressed.
#[derive(Clone, Copy, Debug)]
pub struct Input {
    /// Since anything at all, down to moving the mouse.
    pub since_any: Duration,
    /// Since a key or a mouse button was pressed or let go.
    pub since_press: Duration,
    /// Since a mouse button was let go, which is what makes a button or a menu
    /// item copy.
    pub since_click: Duration,
    pub command_held: bool,
    pub button_held: bool,
}

impl Input {
    pub fn now() -> Self {
        use CGEventType as Kind;
        const USER: CGEventSourceStateID = CGEventSourceStateID::CombinedSessionState;
        let since = |kinds: &[Kind]| {
            let ages = kinds
                .iter()
                .map(|&k| CGEventSource::seconds_since_last_event_type(USER, k));
            Duration::try_from_secs_f64(ages.fold(f64::MAX, f64::min)).unwrap_or(Duration::MAX)
        };
        let since_click = since(&[Kind::LeftMouseUp, Kind::RightMouseUp]);
        let since_down = since(&[Kind::LeftMouseDown, Kind::RightMouseDown]);
        // Pressing Command by itself only changes the flags.
        let since_key = since(&[Kind::KeyDown, Kind::FlagsChanged]);
        let since_press = since_click.min(since_down).min(since_key);
        let since_move = since(&[
            Kind::MouseMoved,
            Kind::LeftMouseDragged,
            Kind::RightMouseDragged,
            Kind::ScrollWheel,
        ]);
        Self {
            since_any: since_press.min(since_move),
            since_press,
            since_click,
            command_held: CGEventSource::flags_state(USER).contains(CGEventFlags::MaskCommand),
            button_held: since_down < since_click,
        }
    }
}

/// The user may be copying at this very moment.
const BURST: Duration = ms(25);
/// Somebody is there. A hand is on the mouse for longer than this before it
/// clicks, but Command and C come without a warning. So this lasts for as long
/// as people read without touching anything.
pub const ACTIVE: Duration = ms(100);
/// Often enough that the first move of the mouse is noticed before the click.
const QUIET: Duration = ms(250);
const IDLE: Duration = ms(1000);
/// Nobody can receive a copy, but when it was made must be known later.
const BACKGROUND: Duration = ms(2000);

pub fn interval(activity: Activity, input: Input) -> Option<Duration> {
    match activity {
        Activity::Paused => return None,
        Activity::Background => return Some(BACKGROUND),
        Activity::Active => {}
    }
    let copying = input.command_held || input.button_held || input.since_click < ms(300);
    Some(match input.since_any {
        // Held for longer than that is no copy, and may be stuck.
        _ if copying && input.since_press < ms(3000) => BURST,
        d if d < ms(120_000) => ACTIVE,
        d if d < ms(600_000) => QUIET,
        _ => IDLE,
    })
}

#[cfg(test)]
mod tests;
