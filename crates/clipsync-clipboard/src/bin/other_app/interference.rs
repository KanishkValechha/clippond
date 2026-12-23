//! Gets between the helper and the pasteboard.

use super::playing::{board, write_text};
use clipsync_clipboard::{
    conformance::{Steal, World},
    macos::now,
};
use objc2::{
    runtime::{AnyObject, Bool, Imp, Sel},
    sel,
};
use objc2_app_kit::{NSPasteboard, NSPasteboardContentsOptions};
use objc2_foundation::{NSData, NSString};
use std::{
    fs::File,
    io::Write,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    time::Duration,
};

type Prepare = extern "C-unwind" fn(&NSPasteboard, Sel, NSPasteboardContentsOptions) -> isize;
type WriteAll = extern "C-unwind" fn(&NSPasteboard, Sel, &AnyObject) -> Bool;
type DataFor = extern "C-unwind" fn(&NSPasteboard, Sel, &NSString) -> *mut NSData;
type Count = extern "C-unwind" fn(&NSPasteboard, Sel) -> isize;
static REAL: OnceLock<Real> = OnceLock::new();
struct Real {
    pasteboard: String,
    prepare: Prepare,
    write: WriteAll,
    data: DataFor,
    count: Count,
}
/// What the change number still seems to be, and until when.
static OLD_COUNT: Mutex<Option<(Duration, isize)>> = Mutex::new(None);

/// Gets between the helper and the pasteboard, to see how it writes and to be
/// quicker than any other process could.
pub fn interfere(name: &str, board: &NSPasteboard) {
    let class = AnyObject::class(board);
    let prepare = class
        .instance_method(sel!(prepareForNewContentsWithOptions:))
        .unwrap();
    let write = class.instance_method(sel!(writeObjects:)).unwrap();
    let data = class.instance_method(sel!(dataForType:)).unwrap();
    let count = class.instance_method(sel!(changeCount)).unwrap();
    // SAFETY: the types are those of the four methods, and the new ones do
    // the same as the old, which they call.
    unsafe {
        let real = Real {
            pasteboard: name.to_string(),
            prepare: std::mem::transmute::<Imp, Prepare>(prepare.implementation()),
            write: std::mem::transmute::<Imp, WriteAll>(write.implementation()),
            data: std::mem::transmute::<Imp, DataFor>(data.implementation()),
            count: std::mem::transmute::<Imp, Count>(count.implementation()),
        };
        REAL.set(real).ok().unwrap();
        prepare.set_implementation(std::mem::transmute::<Prepare, Imp>(prepare_for_new));
        write.set_implementation(std::mem::transmute::<WriteAll, Imp>(write_all));
        data.set_implementation(std::mem::transmute::<DataFor, Imp>(data_for));
        count.set_implementation(std::mem::transmute::<Count, Imp>(count_of));
    }
}

/// Without a crash report, of which the user would get dozens.
pub fn die() -> ! {
    // SAFETY: it only ends the process.
    unsafe { libc::_exit(1) }
}

/// Has another process copy something. Only once, and true if this is when.
fn have_stolen(when: Steal) -> bool {
    static STOLEN: AtomicBool = AtomicBool::new(false);
    let name = &REAL.get().unwrap().pasteboard;
    let now = World::of(name).steal == Some(when) && !STOLEN.swap(true, Relaxed);
    if now {
        let me = std::env::current_exe().unwrap();
        let done = std::process::Command::new(me)
            .args(["--steal", name])
            .status()
            .unwrap();
        assert!(done.success());
    }
    now
}

pub fn steal(name: &str) {
    assert!(write_text(&board(name), "stolen"));
}

extern "C-unwind" fn prepare_for_new(
    board: &NSPasteboard,
    name: Sel,
    options: NSPasteboardContentsOptions,
) -> isize {
    let Real {
        pasteboard,
        prepare,
        ..
    } = REAL.get().unwrap();
    have_stolen(Steal::BeforeClearing);
    let mut file = File::options()
        .create(true)
        .append(true)
        .open(World::writes(pasteboard))
        .unwrap();
    writeln!(file, "{}", options.0).unwrap();
    prepare(board, name, options)
}

extern "C-unwind" fn write_all(board: &NSPasteboard, name: Sel, all: &AnyObject) -> Bool {
    let Real {
        pasteboard, write, ..
    } = REAL.get().unwrap();
    let before = board.changeCount();
    have_stolen(Steal::BeforeWriting);
    if have_stolen(Steal::BeforeWritingUnseen) {
        *OLD_COUNT.lock().unwrap() = Some((now() + Duration::from_millis(5), before));
    }
    let done = write(board, name, all);
    if World::of(pasteboard).die_after_write {
        die();
    }
    done
}

extern "C-unwind" fn data_for(board: &NSPasteboard, name: Sel, kind: &NSString) -> *mut NSData {
    static ASKED: AtomicU32 = AtomicU32::new(0);
    let Real {
        pasteboard, data, ..
    } = REAL.get().unwrap();
    if ASKED.fetch_add(1, Relaxed) < World::of(pasteboard).nothing_at_first {
        return std::ptr::null_mut();
    }
    data(board, name, kind)
}

extern "C-unwind" fn count_of(board: &NSPasteboard, name: Sel) -> isize {
    match *OLD_COUNT.lock().unwrap() {
        Some((until, old)) if now() < until => old,
        _ => (REAL.get().unwrap().count)(board, name),
    }
}
