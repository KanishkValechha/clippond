//! Turns what apps hand over into what we send, whatever way they encode it.

use super::names;
use crate::{Format, is_web_address};
use bytes::Bytes;

/// The content of a format, as it came under this name.
pub fn decode(format: Format, name: &str, raw: Bytes) -> Bytes {
    match format {
        Format::Text | Format::Html => text(name, raw),
        Format::Url if name.eq_ignore_ascii_case(names::URI_LIST) => {
            links(&raw).next().unwrap_or_default().to_vec().into()
        }
        // The address, and its title in the next line.
        Format::Url => {
            let both = utf16(&raw, u16::from_le_bytes);
            let address = both.lines().next().unwrap_or_default();
            Bytes::copy_from_slice(address.as_bytes())
        }
        Format::Rtf | Format::Png | Format::Files => raw,
    }
}

fn text(name: &str, raw: Bytes) -> Bytes {
    match raw[..] {
        [0xff, 0xfe, ..] => utf16(&raw[2..], u16::from_le_bytes).into(),
        [0xfe, 0xff, ..] => utf16(&raw[2..], u16::from_be_bytes).into(),
        // These two are older than Unicode. Most apps give us UTF-8 all the same.
        _ if ["STRING", "TEXT"].contains(&name) && std::str::from_utf8(&raw).is_err() => {
            let latin1: String = raw.iter().map(|b| char::from(*b)).collect();
            latin1.into()
        }
        _ => raw,
    }
}

fn utf16(raw: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    let units = raw.as_chunks::<2>().0.iter().map(|b| unit(*b));
    char::decode_utf16(units.skip_while(|u| *u == 0xfeff))
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

fn links(list: &[u8]) -> impl Iterator<Item = &[u8]> {
    let lines = list.split(|b| *b == b'\n').map(<[u8]>::trim_ascii);
    lines.filter(|l| !l.is_empty() && !l.starts_with(b"#"))
}

/// What a `text/uri-list` stands for. None if it is several links, which only
/// the text beside it holds together.
pub fn meaning_of(list: &[u8]) -> Option<Format> {
    let all: Vec<_> = links(list).collect();
    match all[..] {
        [] => Some(Format::Files),
        _ if !all.iter().all(|l| is_web_address(l)) => Some(Format::Files),
        [_] => Some(Format::Url),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(b: impl Into<Vec<u8>>) -> Bytes {
        Bytes::from(b.into())
    }

    #[test]
    fn text_in_every_encoding() {
        let units = |s: &str, to: fn(u16) -> [u8; 2]| -> Vec<u8> {
            std::iter::once(0xfeff)
                .chain(s.encode_utf16())
                .flat_map(to)
                .collect()
        };
        for (name, given) in [
            ("text/html", units("<b>ü🙂</b>", u16::to_le_bytes)),
            ("text/html", units("<b>ü🙂</b>", u16::to_be_bytes)),
            ("text/html", "<b>ü🙂</b>".into()),
        ] {
            let got = decode(Format::Html, name, raw(given));
            assert_eq!(got, "<b>ü🙂</b>".as_bytes());
        }
        let text = |name, b: &[u8]| decode(Format::Text, name, raw(b));
        assert_eq!(text("STRING", b"\xfc"), "ü".as_bytes());
        assert_eq!(text("STRING", "ü".as_bytes()), "ü".as_bytes());
        assert_eq!(text(names::TEXT, b"\xfc"), &b"\xfc"[..]);
        assert_eq!(text(names::TEXT, b""), &b""[..]);
    }

    #[test]
    fn addresses_come_without_their_title() {
        let firefox: Vec<u8> = "https://a.b/\nA page"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let got = decode(Format::Url, names::URL, raw(firefox));
        assert_eq!(got, &b"https://a.b/"[..]);
        let list = raw("# a comment\r\nhttps://a.b/\r\n");
        let got = decode(Format::Url, names::URI_LIST, list);
        assert_eq!(got, &b"https://a.b/"[..]);
    }

    #[test]
    fn files_and_links() {
        for (list, meaning) in [
            ("file:///tmp/a%20file\r\n", Some(Format::Files)),
            ("sftp://host/file", Some(Format::Files)),
            ("https://a.b/\r\nfile:///x\r\n", Some(Format::Files)),
            ("", Some(Format::Files)),
            ("https://a.b/\r\n", Some(Format::Url)),
            ("https://a.b/\r\nhttps://c.d/\r\n", None),
        ] {
            assert_eq!(meaning_of(list.as_bytes()), meaning, "{list}");
        }
    }
}
