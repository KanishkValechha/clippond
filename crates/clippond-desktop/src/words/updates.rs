//! What the app says about new versions. GitHub is named wherever we ask it.

use super::{computer, devices::ago};
use crate::updates::{Doing, Trouble, this_version};
use clippond_update::{Found, News, Offer};

/// Below the switch for it.
pub const WHAT_GITHUB_SEES: &str = concat!(
    "Once a day, from GitHub. It sees the internet address of this ",
    computer!(),
    " and that it runs Clippond."
);

pub fn offer(offer: &Offer, comes_with_system: bool) -> String {
    let mut words = format!("Clippond {} is out.", offer.version);
    if !offer.notes.is_empty() {
        words = format!("{words} {}", offer.notes);
    }
    if comes_with_system {
        words.push_str(" It comes with your next system update.");
    }
    words
}

pub fn news(news: News) -> String {
    let me = this_version();
    match news {
        News::Updated => format!("Clippond was updated to {me}."),
        News::NotInstalled(v) => format!("Clippond {v} couldn't be installed. This is still {me}."),
        News::WouldNotStart(v) => format!(
            "Clippond {v} didn't start on this {}, so {me} is back.",
            computer!()
        ),
    }
}

pub fn fetching(percent: u8) -> String {
    format!("Getting the update, {percent}%")
}

/// `holds_a_clip` if the clipboard would lose what is on it.
pub fn restart(asked: bool, needs_restart: bool, holds_a_clip: bool) -> String {
    if asked {
        return "Clippond restarts as soon as no clip is on its way.".into();
    }
    let mut words: String = if needs_restart {
        "A new version of Clippond is installed. It is used after a restart.".into()
    } else {
        "The update is ready. Clippond restarts by itself when nobody needs it.".into()
    };
    if holds_a_clip {
        words.push_str(" What you received last may then be gone from the clipboard.");
    }
    words
}

pub fn trouble(why: Trouble) -> &'static str {
    match why {
        Trouble::Offline => "GitHub can't be reached.",
        Trouble::Server => "GitHub has no good answer right now. Try again later.",
        Trouble::NotOurs => "What came isn't what Clippond's makers signed, so it wasn't used.",
        Trouble::Disk => "The update couldn't be saved. The disk may be full.",
        Trouble::Refused => concat!(
            "This ",
            computer!(),
            " doesn't let Clippond replace itself. Download it by hand."
        ),
        Trouble::Broken => concat!("The new version doesn't run on this ", computer!(), "."),
    }
}

/// How looking for a version stands. "Newest" only right after somebody has looked.
pub fn checked(doing: Doing, checked_ms: Option<u64>, now_ms: u64) -> String {
    match (doing, checked_ms) {
        (Doing::Looking, _) => "Looking…".into(),
        (Doing::Looked(Ok(Found::Newest)), _) => "This is the newest version.".into(),
        (Doing::Looked(Ok(Found::Newer)), _) => "There is a new version.".into(),
        (Doing::Looked(Ok(Found::NotForThisSystem(v))), _) => {
            format!("Clippond {v} is out, but it needs a newer system.")
        }
        (Doing::Looked(Err(why)), _) => trouble(why).into(),
        (_, Some(at)) => format!("Last checked {}", ago(at, now_ms)),
        (_, None) => "Not checked yet".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_is_said_only_right_after_looking() {
        const NOW: u64 = 1_800_000_000_000;
        let newest = Doing::Looked(Ok(Found::Newest));
        assert!(checked(newest, Some(NOW), NOW).contains("newest"));
        let later = checked(Doing::Nothing, Some(NOW), NOW + 2 * 86_400_000);
        assert_eq!(later, "Last checked 2 days ago");
        let old = Doing::Looked(Ok(Found::NotForThisSystem("2".parse().unwrap())));
        assert!(checked(old, Some(NOW), NOW).contains("needs a newer system"));
    }

    #[test]
    fn a_clip_that_would_go_is_mentioned() {
        assert!(restart(false, true, true).contains("gone from the clipboard"));
        assert!(!restart(false, true, false).contains("clipboard"));
    }

    #[test]
    fn the_switch_says_what_github_sees() {
        for fact in ["Once a day", "GitHub", "internet address", "runs Clippond"] {
            assert!(WHAT_GITHUB_SEES.contains(fact), "{fact}");
        }
    }
}
