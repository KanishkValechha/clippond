//! What the app says. Short, plain, and never more hopeful than the truth.

mod clips;
mod devices;
mod notices;
#[cfg(test)]
mod tests;
mod updates;

/// What people call the thing that this runs on. A macro, so that `concat!` takes it.
#[cfg(target_os = "macos")]
macro_rules! computer {
    () => {
        "Mac"
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! computer {
    () => {
        "computer"
    };
}
pub(crate) use computer;

/// The key for shortcuts, together with this one.
#[cfg(target_os = "macos")]
macro_rules! shortcut {
    ($key:literal) => {
        concat!("cmd-", $key)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! shortcut {
    ($key:literal) => {
        concat!("ctrl-", $key)
    };
}
pub(crate) use shortcut;

pub use clips::{Direction, clip_kind, clip_status, first_clip, it_works};
pub use devices::{device_detail, device_line, icon, state, summary};
pub use notices::{Problem, notice, pairing_error};
pub use updates::{WHAT_GITHUB_SEES, checked, fetching, news, offer, restart, trouble};

/// A name inside a sentence. The marks around it keep one that is written from
/// right to left from turning the rest of the sentence around.
pub fn quoted(name: &str) -> String {
    format!("\u{2068}{name}\u{2069}")
}

/// A sentence with names in it reads from left to right, whatever it begins with.
pub fn sentence(text: String) -> String {
    match text.contains('\u{2068}') {
        true => format!("\u{200e}{text}"),
        false => text,
    }
}

/// "Tablet, Server and 3 more"
pub fn names(all: &[&str]) -> String {
    let all: Vec<_> = all.iter().map(|n| quoted(n)).collect();
    sentence(match all.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
    })
}

/// "482 913", because people read a code in halves.
pub fn grouped(code: &str) -> String {
    match code.split_at_checked(3) {
        Some((a, b)) if !b.is_empty() => format!("{a} {b}"),
        _ => code.into(),
    }
}

/// "4 8 2, 9 1 3". Otherwise a screen reader says "four hundred and eighty-two
/// thousand".
pub fn spelled(code: &str) -> String {
    let digits = |s: &str| s.chars().map(String::from).collect::<Vec<_>>().join(" ");
    match code.split_at_checked(3) {
        Some((a, b)) if !b.is_empty() => format!("{}, {}", digits(a), digits(b)),
        _ => digits(code),
    }
}
