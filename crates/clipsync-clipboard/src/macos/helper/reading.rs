//! Reading what others have copied.

use super::{Helper, send_with};
use crate::macos::{
    names::{self, Names},
    wire::News,
};
use crate::*;
use objc2::rc::Retained;
use objc2_foundation::{NSData, NSString};

/// A screenshot is large as TIFF, and small as the PNG it is turned into.
const TIFF_MAX: u64 = 256 << 20;

struct Found {
    parts: Vec<(Format, Retained<NSData>)>,
    /// The image is a TIFF, which the app has converted.
    tiff: bool,
}

impl Helper {
    pub(super) fn read(&mut self, call: u64, at: Generation, want: &[Format], max_bytes: u64) {
        let found = self.fetch(at, want, max_bytes);
        if matches!(found, Err(ReadError::Changed)) {
            self.look_soon();
        }
        let (parts, tiff, result) = match found {
            Ok(Found { parts, tiff }) => {
                let sizes = parts.iter().map(|(f, d)| (*f, d.len() as u64)).collect();
                (parts, tiff, Ok(sizes))
            }
            Err(e) => (Vec::new(), false, Err(e)),
        };
        // SAFETY: nobody changes the data while it is being sent.
        let content = parts.iter().map(|(_, d)| unsafe { d.as_bytes_unchecked() });
        let content: Vec<_> = content.collect();
        send_with(&News::Read { call, result, tiff }, &content);
    }

    fn fetch(
        &mut self,
        at: Generation,
        want: &[Format],
        max_bytes: u64,
    ) -> Result<Found, ReadError> {
        self.check_access();
        if self.access != Access::Allowed {
            return Err(ReadError::Denied);
        }
        if self.count() != at.0 {
            return Err(ReadError::Changed);
        }
        let data = |name: &str| self.setup.pasteboard.dataForType(&NSString::from_str(name));
        // An app may add a marker after the text, and it means the same then.
        let private = |n: &Names| n.flags != Flags::default();
        let offered = self.names();
        if private(&offered) {
            return Err(ReadError::Gone);
        }
        let (mut parts, mut tiff) = (Vec::new(), false);
        for &f in want.iter().filter(|f| offered.formats.contains(f)) {
            let Some(mut name) = names::of(f) else {
                continue;
            };
            // Asked for a TIFF that nobody offered, the system makes one up.
            if f == Format::Png && !offered.has_png {
                (name, tiff) = (names::TIFF, true);
            }
            let d = self.read_with_retries(at, || data(name));
            let Some(d) = d.filter(|d| !d.is_empty()) else {
                continue;
            };
            if f == Format::Png && tiff && d.len() as u64 > TIFF_MAX {
                return Err(ReadError::TooLarge);
            }
            parts.push((f, d));
        }
        if self.count() != at.0 {
            return Err(ReadError::Changed);
        }
        if parts.is_empty() || private(&self.names()) {
            return Err(ReadError::Gone);
        }
        // How large a TIFF will be as PNG remains to be seen.
        fit(&mut parts, max_bytes, |(f, d)| {
            if *f == Format::Png && tiff {
                0
            } else {
                d.len()
            }
        })?;
        Ok(Found { parts, tiff })
    }

    pub(super) fn paste(&mut self, call: u64, max_bytes: u64) {
        self.check_access();
        let text = if self.access == Access::Allowed {
            self.text(names::TEXT)
                .filter(|t| !t.is_empty())
                .ok_or(ReadError::Gone)
        } else {
            Err(ReadError::Denied)
        };
        let text = text.and_then(|t| {
            if t.len() as u64 > max_bytes {
                Err(ReadError::TooLarge)
            } else {
                Ok(t)
            }
        });
        let result = text
            .as_ref()
            .map(|t| vec![(Format::Text, t.len() as u64)])
            .map_err(|e| *e);
        let content: Vec<_> = text.iter().map(|t| t.as_bytes()).collect();
        send_with(
            &News::Read {
                call,
                result,
                tiff: false,
            },
            &content,
        );
    }
}
