//! Putting clips on the pasteboard, unless somebody has copied something since.

use super::{Helper, ms, send};
use crate::macos::{
    names::{self, Filled},
    now,
    wire::News,
};
use crate::*;
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{NSPasteboardContentsOptions, NSPasteboardItem};
use objc2_foundation::{NSArray, NSData, NSString};

/// How we introduce ourselves to other clipboard tools.
const BUNDLE_ID: &str = "app.clippond";

/// What came of putting something on the pasteboard.
struct Put {
    /// The change number that is ours.
    count: u64,
    done: bool,
}

impl Helper {
    pub(super) fn write(
        &mut self,
        call: u64,
        id: ClipId,
        expected: Generation,
        content: Vec<(Format, Vec<u8>)>,
    ) {
        let refuse = |why: &str| answer_write(call, Err(WriteError(why.into())));
        if content
            .iter()
            .all(|(f, b)| names::of(*f).is_none() || b.is_empty())
        {
            return refuse("there is nothing to write");
        }
        let item = NSPasteboardItem::new();
        if !fill(&item, id, content) {
            return refuse("the pasteboard refused a format");
        }
        // With everything ready, there is as little time as possible between
        // this and the write.
        let before = self.count();
        if expected.0 != before {
            // The helper before this one may have done it and died before it
            // could say so.
            self.check_access();
            if self.markers(Generation(before), &self.names()).0 == Some(id) {
                return answer_write(call, Ok(self.note_own_write(before)));
            }
            return self.too_late(call, before);
        }
        let put = self.put(item, NSPasteboardContentsOptions::CurrentHostOnly);
        let last = self.count_after(&put);
        if last != put.count {
            // Somebody took over while we were writing, and theirs is intact.
            self.too_late(call, last);
        } else if put.done {
            let result = Ok(self.note_own_write(put.count));
            // It moves by one for us. If it moved further, somebody copied since
            // the count above. That is gone now and can't be brought back.
            let covered = put.count != before + 1;
            send(News::Written {
                call,
                result,
                covered,
            });
        } else {
            refuse("the pasteboard refused the clip");
        }
    }

    /// Replaces whatever is on the pasteboard.
    fn put(&self, item: Retained<NSPasteboardItem>, options: NSPasteboardContentsOptions) -> Put {
        let board = &self.setup.pasteboard;
        let count = board.prepareForNewContentsWithOptions(options) as u64;
        let item = ProtocolObject::from_retained(item);
        let done = board.writeObjects(&NSArray::from_retained_slice(&[item]));
        Put { count, done }
    }

    /// If it failed because somebody copied, the number may take a moment to
    /// show it.
    fn count_after(&self, put: &Put) -> u64 {
        let mut last = self.count();
        for _ in 0..20 {
            if put.done || last != put.count {
                break;
            }
            std::thread::sleep(ms(1));
            last = self.count();
        }
        last
    }

    /// The user's own copy wins. The app hears about that copy first.
    fn too_late(&mut self, call: u64, count: u64) {
        self.late_writes.push(call);
        let known = self.start.seen == Some(Generation(count));
        if known || self.start.activity == Activity::Paused {
            return self.answer_late_writes();
        }
        self.look_soon();
    }

    /// Our own writes are no news, unless nobody has been told anything yet.
    fn note_own_write(&mut self, count: u64) -> WriteOutcome {
        let g = Generation(count);
        self.pending = None;
        self.start.filled = Filled::Known;
        self.start.last_look = now();
        self.start.seen = self.start.seen.map(|_| g);
        self.answer_late_writes();
        WriteOutcome::Written(g)
    }

    pub(super) fn copy(&mut self, call: u64, secret: bool, content: Vec<(Format, Vec<u8>)>) {
        let item = NSPasteboardItem::new();
        let set = |name: &str, bytes| set(&item, name, bytes);
        let mut good = set(names::SOURCE, BUNDLE_ID.into());
        for (_, text) in content {
            good &= set(names::TEXT, text);
        }
        if secret {
            good &= set(names::CONCEALED, b"1".into());
        }
        if good {
            // A secret should not go on to other devices through Apple either.
            let options = if secret {
                NSPasteboardContentsOptions::CurrentHostOnly
            } else {
                NSPasteboardContentsOptions::empty()
            };
            good = self.put(item, options).done;
        }
        let failed = || WriteError("the pasteboard refused the text".into());
        send(News::Copied {
            call,
            result: good.then_some(()).ok_or_else(failed),
        });
        // It is news like any other copy.
        self.look_soon();
    }
}

pub(super) fn answer_write(call: u64, result: Result<WriteOutcome, WriteError>) {
    send(News::Written {
        call,
        result,
        covered: false,
    });
}

fn set(item: &NSPasteboardItem, name: &str, bytes: Vec<u8>) -> bool {
    item.setData_forType(&NSData::from_vec(bytes), &NSString::from_str(name))
}

/// Everything that goes on the pasteboard for one clip, all of it finished, so
/// that pasting never has to wait for us.
fn fill(item: &NSPasteboardItem, id: ClipId, content: Vec<(Format, Vec<u8>)>) -> bool {
    let set = |name: &str, bytes| set(item, name, bytes);
    let address = content
        .iter()
        .find(|(f, b)| *f == Format::Text && is_web_address(b));
    let address = address.map(|(_, b)| b.clone());
    let mut good = true;
    for (f, bytes) in content {
        let Some(name) = names::of(f) else { continue };
        good &= set(
            name,
            if f == Format::Html {
                names::with_charset(&bytes)
            } else {
                bytes
            },
        );
    }
    if let Some(a) = address {
        good &= set(names::URL, a);
    }
    good && set(names::CLIP_ID, id.to_hex().into_bytes()) && set(names::SOURCE, BUNDLE_ID.into())
}
