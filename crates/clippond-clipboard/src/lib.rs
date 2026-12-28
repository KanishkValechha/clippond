//! One small trait for watching, reading and writing the system clipboard.
//!
//! Reading happens in two steps. A change is first reported as a [`Snapshot`]
//! holding only names and privacy markers, so the caller can apply its rules
//! before any content is touched.

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use std::{fmt, time::Duration};

#[cfg(feature = "testing")]
pub mod conformance;
pub mod fake;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;

/// The backend for the system this is built for.
#[cfg(target_os = "linux")]
pub use linux::LinuxClipboard as SystemClipboard;
#[cfg(target_os = "macos")]
pub use macos::MacClipboard as SystemClipboard;

/// Identifies one state of the system clipboard. Compare only for equality.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Serialize, Deserialize)]
pub struct Generation(pub u64);

/// A clip's random 128-bit name, carried on the clipboard as a private marker.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct ClipId(pub [u8; 16]);

impl ClipId {
    pub fn to_hex(self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }
    pub fn from_hex(s: &str) -> Option<Self> {
        if s.len() != 32 || !s.is_ascii() {
            return None;
        }
        let mut out = [0; 16];
        for (i, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
        }
        Some(Self(out))
    }
}
impl fmt::Debug for ClipId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", &self.to_hex()[..8])
    }
}
impl From<ClipId> for String {
    fn from(id: ClipId) -> Self {
        id.to_hex()
    }
}
impl TryFrom<String> for ClipId {
    type Error = &'static str;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::from_hex(&s).ok_or("not a clip id")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash, Serialize, Deserialize)]
pub enum Format {
    Text,
    Html,
    Rtf,
    Png,
    /// A copied file. Reported so the caller can say why nothing was sent.
    Files,
    /// An address apart from the text. A copied link has one, and so does an
    /// image copied from a web page. It only helps to tell what was copied, and
    /// travels as text.
    Url,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Flags {
    /// A password or other secret.
    pub concealed: bool,
    /// On the clipboard only for a moment, for example by a text expander.
    pub transient: bool,
    /// Written by software without the user copying anything.
    pub auto_generated: bool,
    /// Arrived through Apple's Universal Clipboard. Reading it would make
    /// macOS fetch it from the other device.
    pub apple_remote: bool,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub generation: Generation,
    /// Names only. Nothing has been read yet.
    pub formats: Vec<Format>,
    /// There is nothing at all, not even in a format we don't know. Without
    /// formats something may still be there that people would miss.
    pub empty: bool,
    pub flags: Flags,
    /// Set when we wrote this clip.
    pub own_clip: Option<ClipId>,
    /// Best guess at the app that wrote it. Never a security guarantee.
    pub source_app: Option<String>,
    /// The change happened at most this long ago. Zero stands for just now, give
    /// or take the second or so between two looks.
    pub age_at_most: Duration,
    /// How long since the user last pressed a key or clicked, if known.
    pub since_input: Option<Duration>,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Access {
    Allowed,
    /// The system wants the user to allow reading first.
    NeedsUser,
    Denied,
    Unsupported(String),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Event {
    /// Somebody copied something, just now.
    Changed(Snapshot),
    /// What is on the clipboard as watching begins. Nobody knows when it was
    /// copied, so its `age_at_most` means nothing.
    Current(Snapshot),
    AccessChanged(Access),
}

/// Content for one clip, each format complete.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ClipData {
    pub parts: Vec<(Format, Bytes)>,
}

impl ClipData {
    pub fn text(s: impl Into<String>) -> Self {
        Self {
            parts: vec![(Format::Text, Bytes::from(s.into()))],
        }
    }
    pub fn png(b: impl Into<Bytes>) -> Self {
        Self {
            parts: vec![(Format::Png, b.into())],
        }
    }
    pub fn with(mut self, f: Format, b: impl Into<Bytes>) -> Self {
        self.parts.push((f, b.into()));
        self
    }
    pub fn get(&self, f: Format) -> Option<&Bytes> {
        self.parts.iter().find(|(k, _)| *k == f).map(|(_, b)| b)
    }
    pub fn as_text(&self) -> Option<&str> {
        self.get(Format::Text)
            .and_then(|b| std::str::from_utf8(b).ok())
    }
    pub fn len(&self) -> usize {
        self.parts.iter().map(|(_, b)| b.len()).sum()
    }
    pub fn is_empty(&self) -> bool {
        self.parts.iter().all(|(_, b)| b.is_empty())
    }
}

// Content must never reach a log by accident.
impl fmt::Debug for ClipData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.parts.iter().map(|(k, b)| (k, b.len())))
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Limits {
    pub max_bytes: u64,
    /// For the app that owns the data. If a picture has to be converted, that may
    /// take several times as long.
    pub timeout: Duration,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_bytes: 50 << 20,
            timeout: Duration::from_secs(2),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ReadError {
    /// Something newer was copied. Another event is on its way.
    Changed,
    /// The app that owns the data did not answer. Do not retry.
    TimedOut,
    TooLarge,
    Denied,
    Gone,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum WriteOutcome {
    Written(Generation),
    /// The user copied something newer, so nothing was written.
    Superseded,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct WriteError(pub String);

/// How closely to watch for copies.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Activity {
    /// A device is connected and waiting for copies.
    Active,
    /// Nobody can receive a copy now, but one may reconnect soon.
    Background,
    /// Do not look at the clipboard at all.
    Paused,
}

pub type EventSink = Box<dyn Fn(Event) + Send + Sync>;

/// `read` and `write` block, so call them from a worker thread and never from
/// the UI.
///
/// A backend tells what it finds apart from what it sees happen:
///
/// - Right after `subscribe` it sends one [`Event::Current`], even if the
///   clipboard is empty.
/// - While [`Activity::Paused`] it sends nothing about the clipboard. Whatever
///   was copied meanwhile is never reported as [`Event::Changed`]. When watching
///   starts again it sends one more [`Event::Current`], changed or not.
/// - Every other change is an [`Event::Changed`]. That may include our own writes,
///   even before `write` returns, and then `own_clip` is set.
pub trait Clipboard: Send + Sync {
    /// Sets the one receiver of events. Call once, before anything else.
    fn subscribe(&self, sink: EventSink);
    fn access(&self) -> Access;
    /// Reads only the named formats, in that order, skipping any that are absent.
    /// The first one that is there matters most. If it is too large, so is the
    /// clip. Any other that doesn't fit beside those before it is left out.
    fn read(&self, at: Generation, want: &[Format], limits: Limits) -> Result<ClipData, ReadError>;
    /// Writes every format at once, or nothing if the clipboard has moved on
    /// since `expected`. So nobody can write over what they have yet to hear of.
    fn write(
        &self,
        clip: &ClipData,
        id: ClipId,
        expected: Generation,
    ) -> Result<WriteOutcome, WriteError>;
    /// Whether it hears of every copy. If not, nobody can tell what is still there.
    fn sees_copies(&self) -> bool {
        true
    }
    /// Never waits for a `read` or `write`, so any thread may call it.
    fn set_activity(&self, activity: Activity);
}

/// Copying and pasting in our own windows. The engine has no use for it. These
/// block as well.
pub trait ByHand: Send + Sync {
    /// The text that is there now, even if it is private, because the user asks
    /// for it.
    fn paste(&self, limits: Limits) -> Result<String, ReadError>;
    /// Counts as a copy by the user. A secret one is marked, so that it isn't
    /// sent to other devices and clipboard histories leave it out.
    fn copy(&self, text: &str, secret: bool) -> Result<(), WriteError>;
}

/// Drops what doesn't fit, as [`Clipboard::read`] promises.
pub fn fit<T>(
    parts: &mut Vec<(Format, T)>,
    max: u64,
    len: impl Fn(&(Format, T)) -> usize,
) -> Result<(), ReadError> {
    if parts.first().is_some_and(|p| len(p) as u64 > max) {
        return Err(ReadError::TooLarge);
    }
    let mut left = max;
    parts.retain(|p| {
        let rest = left.checked_sub(len(p) as u64);
        left = rest.unwrap_or(left);
        rest.is_some()
    });
    Ok(())
}

/// Whether the text is one web address and nothing else.
pub fn is_web_address(text: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(text) else {
        return false;
    };
    let Some((scheme, rest)) = text.split_once("://") else {
        return false;
    };
    let web = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
    let bad = |c: char| {
        !c.is_ascii_graphic() || matches!(c, '"' | '<' | '>' | '\\' | '`' | '{' | '}' | '|' | '^')
    };
    web && rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '[') && !rest.contains(bad)
}

/// The marker we add when writing HTML, because some apps guess the wrong
/// encoding without one. Removed again when reading.
pub const HTML_CHARSET: &str = "<meta charset=\"utf-8\">";

/// Makes the same content produce the same bytes on every system.
pub fn normalise(data: &mut ClipData) {
    data.parts.retain(|(_, b)| !b.is_empty());
    data.parts.sort_by_key(|(f, _)| *f);
    data.parts.dedup_by_key(|(f, _)| *f);
    for (f, b) in &mut data.parts {
        match f {
            Format::Text if b.windows(2).any(|w| w == b"\r\n") => {
                let mut out = Vec::with_capacity(b.len());
                let mut i = 0;
                while i < b.len() {
                    if b[i] == b'\r' && b.get(i + 1) == Some(&b'\n') {
                        i += 1;
                    }
                    out.push(b[i]);
                    i += 1;
                }
                *b = out.into();
            }
            Format::Html if b.starts_with(HTML_CHARSET.as_bytes()) => {
                *b = b.slice(HTML_CHARSET.len()..);
            }
            _ => {}
        }
    }
    data.parts.retain(|(_, b)| !b.is_empty());
}

/// Width and height from a PNG header, without decoding it.
pub fn png_size(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 24 || &b[..8] != b"\x89PNG\r\n\x1a\n" || &b[12..16] != b"IHDR" {
        return None;
    }
    let n = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    Some((n(16), n(20)))
}

/// A small PNG header can promise gigabytes of pixels to whoever pastes it.
pub fn png_is_reasonable(b: &[u8]) -> bool {
    png_size(b).is_some_and(|(w, h)| image_is_reasonable(w, h))
}

pub(crate) fn image_is_reasonable(w: u32, h: u32) -> bool {
    w > 0 && h > 0 && w <= 32_768 && h <= 32_768 && u64::from(w) * u64::from(h) <= 150_000_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalising() {
        let mut d = ClipData::default()
            .with(Format::Html, format!("{HTML_CHARSET}<b>x</b>"))
            .with(Format::Rtf, "")
            .with(Format::Text, "a\r\nb\rc\n\n ");
        normalise(&mut d);
        assert_eq!(d.as_text(), Some("a\nb\rc\n\n "));
        assert_eq!(&d.get(Format::Html).unwrap()[..], b"<b>x</b>");
        assert_eq!(d.parts.len(), 2);
        assert_eq!(d.parts[0].0, Format::Text);
    }

    #[test]
    fn debug_never_prints_content() {
        assert!(!format!("{:?}", ClipData::text("hunter2")).contains("hunter2"));
    }

    #[test]
    fn web_addresses() {
        for yes in [
            "https://a.b/c?d=e#f",
            "HTTP://localhost:80",
            "http://[::1]/",
        ] {
            assert!(is_web_address(yes.as_bytes()), "{yes}");
        }
        for no in [
            "https://",
            "https:///x",
            "ftp://a.b",
            "https://a.b ",
            "https://a.b\n",
            "see https://a.b",
            "https://a.b https://c.d",
            "https://a.b/ü",
            "a.b",
            "",
            "mailto:a@b.c",
            "https://a.b/<x>",
        ] {
            assert!(!is_web_address(no.as_bytes()), "{no}");
        }
    }

    #[test]
    fn what_does_not_fit_is_left_out() {
        let of = |sizes: &[(Format, usize)], max| {
            let mut parts = sizes.to_vec();
            fit(&mut parts, max, |p| p.1).map(|()| parts.iter().map(|p| p.0).collect::<Vec<_>>())
        };
        use Format::*;
        let all = [(Text, 5), (Rtf, 20), (Html, 5)];
        assert_eq!(of(&all, 30), Ok(vec![Text, Rtf, Html]));
        assert_eq!(of(&all, 29), Ok(vec![Text, Rtf]));
        assert_eq!(of(&all, 10), Ok(vec![Text, Html]));
        assert_eq!(of(&all, 4), Err(ReadError::TooLarge));
        assert_eq!(of(&[], 0), Ok(vec![]));
    }

    #[test]
    fn huge_png_dimensions_are_refused() {
        let mut h = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        h.extend(60_000u32.to_be_bytes());
        h.extend(60_000u32.to_be_bytes());
        assert!(!png_is_reasonable(&h));
        assert!(!png_is_reasonable(b"nope"));
    }
}
