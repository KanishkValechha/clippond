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
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(100_000);

    /// Nothing was pressed for long.
    fn after(any: Duration) -> Input {
        Input {
            since_any: any,
            since_press: LONG,
            since_click: LONG,
            command_held: false,
            button_held: false,
        }
    }

    #[test]
    fn slows_down_as_the_user_goes_quiet() {
        let next = |any| interval(Activity::Active, after(ms(any))).unwrap();
        assert_eq!([0, 119_999].map(next), [ACTIVE; 2]);
        assert_eq!([120_000, 599_999].map(next), [QUIET; 2]);
        assert_eq!([600_000, u64::MAX].map(next), [IDLE; 2]);
    }

    #[test]
    fn hurries_when_a_copy_is_likely() {
        let pressed = |ago| Input {
            since_any: ms(ago),
            since_press: ms(ago),
            ..after(LONG)
        };
        let next = |i| interval(Activity::Active, i).unwrap();
        assert_eq!(next(pressed(50)), ACTIVE);
        assert_eq!(
            next(Input {
                command_held: true,
                ..pressed(50)
            }),
            BURST
        );
        assert_eq!(
            next(Input {
                button_held: true,
                ..pressed(50)
            }),
            BURST
        );
        assert_eq!(
            next(Input {
                since_click: ms(299),
                ..pressed(299)
            }),
            BURST
        );
        assert_eq!(
            next(Input {
                since_click: ms(300),
                ..pressed(300)
            }),
            ACTIVE
        );
        // Somebody left a book on the keyboard.
        assert_eq!(
            next(Input {
                command_held: true,
                ..pressed(3000)
            }),
            ACTIVE
        );
    }

    #[test]
    fn hands_do_not_matter_when_nobody_can_receive() {
        let held = Input {
            command_held: true,
            since_press: ms(0),
            ..after(ms(0))
        };
        assert_eq!(interval(Activity::Background, held), Some(BACKGROUND));
        assert_eq!(interval(Activity::Paused, held), None);
    }

    #[test]
    fn input_can_be_asked_for() {
        let i = Input::now();
        assert!(i.since_any <= i.since_press && i.since_press <= i.since_click);
    }

    /// Plays somebody who has read for a while and then copies, at every moment
    /// between two looks. Returns the longest time from the copy to the first
    /// look after it.
    fn slowest(read_for: Duration, hands: &dyn Fn(Duration) -> Input, copy: Duration) -> Duration {
        let first = interval(Activity::Active, after(read_for)).unwrap();
        let phases = (0..first.as_millis() as u64).map(ms);
        let delay = |phase: Duration| {
            // The system may let a longer wait run over by a tenth.
            let mut look = phase + if first > ACTIVE { first / 10 } else { ms(0) };
            while look < copy {
                look += interval(Activity::Active, hands(look)).unwrap();
            }
            look - copy
        };
        phases.map(delay).max().unwrap()
    }

    #[test]
    fn no_copy_by_hand_waits_for_long() {
        // Command goes down, and C 120 ms later.
        let keys = |t: Duration| Input {
            since_any: t,
            since_press: t,
            command_held: true,
            ..after(LONG)
        };
        // The mouse moves for 400 ms, and the button is down for 80.
        let mouse = |t: Duration| {
            let (down, up) = (t.checked_sub(ms(400)), t.checked_sub(ms(480)));
            Input {
                since_any: ms(0),
                since_press: up.or(down).unwrap_or(LONG),
                since_click: up.unwrap_or(LONG),
                button_held: down.is_some() && up.is_none(),
                ..after(LONG)
            }
        };
        for read_for in [5, 90, 119].map(Duration::from_secs) {
            assert!(
                slowest(read_for, &keys, ms(120)) <= ms(100),
                "keys after {read_for:?}"
            );
            assert!(
                slowest(read_for, &mouse, ms(480)) <= ms(100),
                "mouse after {read_for:?}"
            );
        }
        // Back after some minutes. Only the keyboard gives no warning.
        let minutes = Duration::from_secs(300);
        assert!(slowest(minutes, &mouse, ms(480)) <= ms(100));
        assert!(slowest(minutes, &keys, ms(120)) <= ms(275));
    }
}
