//! What the MIME types on a clipboard mean. They come with every copy, so they
//! can be known without asking the app for anything.

use crate::{Format, HTML_CHARSET};
use bytes::Bytes;

pub const TEXT: &str = "text/plain;charset=utf-8";
/// An address and its title, from a browser.
pub const URL: &str = "text/x-moz-url";
pub const HTML: &str = "text/html";
pub const RTF: &str = "text/rtf";
pub const PNG: &str = "image/png";
/// Mostly copied files. But a copied link in a Qt app looks the same.
pub const URI_LIST: &str = "text/uri-list";
/// Holds [`SECRET`] if the clip is a password. Password managers set it, and
/// clipboard histories go by it. We send a clip that has it only if it holds
/// [`NO_SECRET`].
pub const PASSWORD_HINT: &str = "x-kde-passwordManagerHint";
pub const SECRET: &[u8] = b"secret";
pub const NO_SECRET: &[u8] = b"public";
/// Holds the ID of a clip that we wrote.
pub const CLIP_ID: &str = "application/x-clippond-clip-id";

/// What plain text is called, the best first. The rest is there because older
/// apps offer nothing else, and ask for nothing else.
const TEXTS: [&str; 5] = [TEXT, "UTF8_STRING", "text/plain", "STRING", "TEXT"];
const RTFS: [&str; 2] = [RTF, "application/rtf"];
/// File managers add one of these when they copy files.
const FILES: [&str; 2] = [
    "x-special/gnome-copied-files",
    "application/x-kde-cutselection",
];

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub(super) struct Names {
    /// What we understand, in the order the app gave, and what the app calls it.
    pub formats: Vec<(Format, String)>,
    /// A list of files or links. Only its content tells which.
    pub uri_list: Option<String>,
    pub password_hint: Option<String>,
    /// Two names for the hint, which could say different things.
    pub hints_differ: bool,
    pub clip_id: Option<String>,
    pub empty: bool,
}

impl Names {
    pub fn new<'a>(all: impl IntoIterator<Item = &'a str>) -> Self {
        let mut n = Self {
            empty: true,
            ..Self::default()
        };
        // How good the name of each format is. Lower is better.
        let mut ranks: Vec<usize> = Vec::new();
        for name in all {
            n.empty = false;
            let plain = plain(name);
            let is = |other: &str| plain == other.to_ascii_lowercase();
            let place = |names: &[&str]| names.iter().position(|n| is(n));
            if is(PASSWORD_HINT) {
                let first = n.password_hint.get_or_insert_with(|| name.into());
                n.hints_differ |= first != name;
            } else if is(CLIP_ID) {
                n.clip_id = Some(name.into());
            } else if is(URI_LIST) {
                n.uri_list = Some(name.into());
            }
            let known = [
                (Format::Text, place(&TEXTS)),
                (Format::Html, place(&[HTML])),
                (Format::Rtf, place(&RTFS)),
                (Format::Png, place(&[PNG])),
                (Format::Url, place(&[URL])),
                (Format::Files, place(&FILES)),
            ];
            let Some((format, rank)) = known.into_iter().find_map(|(f, r)| Some((f, r?))) else {
                continue;
            };
            match n.formats.iter().position(|(f, _)| *f == format) {
                None => {
                    n.formats.push((format, name.into()));
                    ranks.push(rank);
                }
                Some(i) if rank < ranks[i] => {
                    n.formats[i].1 = name.into();
                    ranks[i] = rank;
                }
                Some(_) => {}
            }
        }
        if n.name_of(Format::Files).is_some() {
            n.uri_list = None;
        }
        n
    }

    pub fn name_of(&self, format: Format) -> Option<&str> {
        let (_, name) = self.formats.iter().find(|(f, _)| *f == format)?;
        Some(name)
    }
}

/// Qt apps write `charset=UTF-8`, and some put a space before it.
fn plain(name: &str) -> String {
    name.replace(' ', "").to_ascii_lowercase()
}

/// Everything that one format is offered as, all with the same content.
pub(super) fn to_offer(format: Format, content: &Bytes) -> Vec<(&'static str, Bytes)> {
    let (names, content): (&[&'static str], _) = match format {
        Format::Text => (&TEXTS, content.clone()),
        Format::Html => (&[HTML], [HTML_CHARSET.as_bytes(), content].concat().into()),
        Format::Rtf => (&RTFS, content.clone()),
        Format::Png => (&[PNG], content.clone()),
        Format::Files | Format::Url => (&[], Bytes::new()),
    };
    names.iter().map(|n| (*n, content.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn formats(all: &[&str]) -> Vec<Format> {
        let found = Names::new(all.iter().copied()).formats;
        found.into_iter().map(|(f, _)| f).collect()
    }

    #[test]
    fn formats_keep_their_order_and_get_the_best_name() {
        // As Firefox offers a copied piece of a page.
        let firefox = Names::new([
            "text/html",
            "text/_moz_htmlcontext",
            "TEXT",
            "text/plain",
            "text/plain;charset=UTF-8",
            "UTF8_STRING",
            "text/x-moz-url",
        ]);
        let named = |f: Format, n: &str| (f, n.to_string());
        assert_eq!(
            firefox.formats,
            [
                named(Format::Html, "text/html"),
                // Spelled as the app spells it, or it wouldn't know what is meant.
                named(Format::Text, "text/plain;charset=UTF-8"),
                named(Format::Url, "text/x-moz-url"),
            ]
        );
        assert_eq!(
            formats(&["application/rtf", "image/PNG", "image/jpeg", "STRING"]),
            [Format::Rtf, Format::Png, Format::Text]
        );
        assert!(formats(&["image/tiff", "text/plain;charset=iso-8859-1"]).is_empty());
    }

    #[test]
    fn markers_are_no_formats() {
        let n = Names::new([PASSWORD_HINT, CLIP_ID]);
        assert!(n.formats.is_empty() && !n.empty);
        assert!(n.password_hint.is_some() && n.clip_id.is_some());
        assert!(Names::new([]).empty);
    }

    #[test]
    fn copied_files() {
        let nautilus = ["x-special/gnome-copied-files", URI_LIST, TEXT];
        assert_eq!(formats(&nautilus), [Format::Files, Format::Text]);
        assert_eq!(Names::new(nautilus).uri_list, None);
        let unsure = Names::new([URI_LIST, TEXT]);
        assert_eq!(unsure.uri_list.as_deref(), Some(URI_LIST));
        assert_eq!(unsure.name_of(Format::Files), None);
    }

    #[test]
    fn what_is_offered_can_be_read_again() {
        for format in [Format::Text, Format::Html, Format::Rtf, Format::Png] {
            let offered = to_offer(format, &Bytes::from_static(b"x"));
            let n = Names::new(offered.iter().map(|(n, _)| *n));
            assert_eq!(n.name_of(format), Some(offered[0].0));
            assert_eq!(n.formats.len(), 1);
        }
        assert!(to_offer(Format::Files, &Bytes::from_static(b"/x")).is_empty());
    }
}
