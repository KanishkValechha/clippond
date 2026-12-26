//! Copies, promises and floods as a test tells it to.

use clippond_clipboard::{
    conformance::{Act, Content, Did, fingerprint, hear, noise},
    macos::{alarm::Alarm, image, names},
};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::{NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardItem, NSPasteboardItemDataProvider, NSPasteboardType,
    NSPasteboardWriting,
};
use objc2_core_foundation::CFRunLoop;
use objc2_foundation::{NSArray, NSData, NSString, NSURL};
use std::{
    cell::RefCell,
    io::{BufRead, Write},
    sync::{Mutex, mpsc},
    time::{Duration, Instant},
};

pub fn board(name: &str) -> Retained<NSPasteboard> {
    assert!(names::is_private(name), "not for tests");
    NSPasteboard::pasteboardWithName(&NSString::from_str(name))
}

pub fn release(board: &NSPasteboard) {
    // SAFETY: the method exists since macOS 10.0, and takes and returns
    // nothing. `objc2-app-kit` leaves it out.
    unsafe { msg_send![board, releaseGlobally] }
}

static TODO: Mutex<Option<mpsc::Receiver<Act>>> = Mutex::new(None);
thread_local! {
    static BOARD: RefCell<Option<Retained<NSPasteboard>>> = const { RefCell::new(None) };
}

/// Does what it is told, and in between keeps its promises, for which the
/// run loop must be running.
pub fn play(name: &str) {
    BOARD.set(Some(board(name)));
    let (tell, todo) = mpsc::channel();
    *TODO.lock().unwrap() = Some(todo);
    let alarm = Alarm::new(next);
    std::thread::spawn(move || {
        let mut lines = std::io::stdin().lock().lines();
        while let Some(act) = hear(&mut lines) {
            tell.send(act).unwrap();
            alarm.ring_in(Some(Duration::ZERO));
        }
        std::process::exit(0);
    });
    CFRunLoop::run();
}

fn next() {
    let todo = TODO.lock().unwrap();
    while let Ok(act) = todo.as_ref().unwrap().try_recv() {
        let board = BOARD.with_borrow(|b| b.clone().unwrap());
        let mut did = Did {
            began_ns: clock(),
            ..Did::default()
        };
        did.well = autoreleasepool(|_| perform(&board, act, &mut did));
        if did.done_ns == 0 {
            did.done_ns = clock();
        }
        did.generation = board.changeCount() as u64;
        let mut out = std::io::stdout().lock();
        writeln!(out, "{}", serde_json::to_string(&did).unwrap()).unwrap();
    }
}

/// The one that the engine's trace events use.
fn clock() -> u64 {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `t` is a valid timespec for the call to fill in.
    unsafe { libc::clock_gettime(libc::CLOCK_UPTIME_RAW, &mut t) };
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
}

pub fn write_text(board: &NSPasteboard, text: &str) -> bool {
    board.clearContents();
    board.setString_forType(&NSString::from_str(text), &NSString::from_str(names::TEXT))
}

fn text(board: &NSPasteboard) -> Option<String> {
    board
        .stringForType(&NSString::from_str(names::TEXT))
        .map(|s| s.to_string())
}

/// Looks as often as it can without keeping a core busy.
fn wait(within_ms: u64, mut f: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while !f() {
        if start.elapsed() > Duration::from_millis(within_ms) {
            return false;
        }
        std::thread::sleep(Duration::from_micros(200));
    }
    true
}

fn perform(board: &NSPasteboard, act: Act, did: &mut Did) -> bool {
    match act {
        Act::Copy { gap_ms, what } => {
            // Made before the clock starts.
            let what: Vec<_> = what.into_iter().map(|(n, c)| (n, bytes(c))).collect();
            did.began_ns = clock();
            board.clearContents();
            if gap_ms > 0 {
                std::thread::sleep(Duration::from_millis(gap_ms));
            }
            let types: Vec<_> = what.iter().map(|(n, _)| NSString::from_str(n)).collect();
            // The old way, because an item refuses names with spaces.
            // SAFETY: there is no owner.
            unsafe { board.addTypes_owner(&NSArray::from_retained_slice(&types), None) };
            let mut all = types.iter().zip(what);
            all.all(|(t, (_, b))| board.setData_forType(Some(&NSData::from_vec(b)), t))
        }
        Act::CopyInSteps { step_ms, what } => {
            board.clearContents();
            what.into_iter().all(|(name, c)| {
                std::thread::sleep(Duration::from_millis(step_ms));
                add(board, &name, bytes(c))
            })
        }
        Act::CopyFiles(paths) => {
            let urls: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = paths
                .iter()
                .map(|p| {
                    let url = NSURL::fileURLWithPath(&NSString::from_str(p));
                    ProtocolObject::from_retained(url)
                })
                .collect();
            board.clearContents();
            board.writeObjects(&NSArray::from_retained_slice(&urls))
        }
        Act::Promise {
            names,
            after_ms,
            mark,
        } => {
            let main = MainThreadMarker::new().unwrap();
            let owner = Owner::alloc(main).set_ivars((after_ms, mark));
            // SAFETY: this is how NSObject is initialised.
            let owner: Retained<Owner> = unsafe { msg_send![super(owner), init] };
            let item = NSPasteboardItem::new();
            let types: Vec<_> = names.iter().map(|n| NSString::from_str(n)).collect();
            let types = NSArray::from_retained_slice(&types);
            let offered = item.setDataProvider_forTypes(ProtocolObject::from_ref(&*owner), &types);
            board.clearContents();
            let item = ProtocolObject::from_retained(item);
            offered && board.writeObjects(&NSArray::from_retained_slice(&[item]))
        }
        Act::Flood { every_ms, times } => {
            let start = Instant::now();
            (1..=times).all(|i| {
                let due = Duration::from_millis(every_ms * i);
                std::thread::sleep(due.saturating_sub(start.elapsed()));
                // Ours only until somebody writes as well.
                autoreleasepool(|_| write_text(board, &format!("flood {i}")));
                did.done_ns = clock();
                true
            })
        }
        Act::RewriteNext { within_ms } => {
            let marker = NSString::from_str(names::CLIP_ID);
            wait(within_ms, || board.dataForType(&marker).is_some())
                && text(board).is_some_and(|t| write_text(board, &t.to_uppercase()))
        }
        Act::AwaitText {
            text: wanted,
            within_ms,
        } => {
            let mut seen = -1;
            wait(within_ms, || {
                let count = board.changeCount();
                if count == seen {
                    return false;
                }
                let found = autoreleasepool(|_| text(board));
                // An empty one may still be filled.
                seen = if found.is_some() { count } else { -1 };
                found.as_ref() == Some(&wanted)
            })
        }
        Act::Contents => {
            for t in board.types().unwrap_or_default().iter() {
                let b = board
                    .dataForType(&t)
                    .map(|d| d.to_vec())
                    .unwrap_or_default();
                did.contents.push((t.to_string(), b.len(), fingerprint(&b)));
            }
            true
        }
    }
}

fn add(board: &NSPasteboard, name: &str, bytes: Vec<u8>) -> bool {
    let t = NSString::from_str(name);
    // SAFETY: there is no owner.
    unsafe {
        board.addTypes_owner(
            &NSArray::from_retained_slice(std::slice::from_ref(&t)),
            None,
        )
    };
    board.setData_forType(Some(&NSData::from_vec(bytes)), &t)
}

fn bytes(c: Content) -> Vec<u8> {
    match c {
        Content::Text(t) => t.into_bytes(),
        Content::Noise { bytes, seed } => noise(bytes, seed),
        Content::Tiff { width, height } => image::sample_tiff(width, height),
        Content::Png { width, height } => {
            image::tiff_to_png(&image::sample_tiff(width, height)).unwrap()
        }
    }
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and this one has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = (Option<u64>, Option<String>)]
    struct Owner;

    unsafe impl NSObjectProtocol for Owner {}

    unsafe impl NSPasteboardItemDataProvider for Owner {
        #[unsafe(method(pasteboard:item:provideDataForType:))]
        fn provide(
            &self,
            board: Option<&NSPasteboard>,
            item: &NSPasteboardItem,
            t: &NSPasteboardType,
        ) {
            let (Some(ms), mark) = self.ivars() else {
                loop {
                    std::thread::park();
                }
            };
            std::thread::sleep(Duration::from_millis(*ms));
            if let (Some(name), Some(board)) = (mark, board) {
                add(board, name, Vec::new());
            }
            item.setData_forType(&NSData::with_bytes(b"promised"), t);
        }
    }
);
