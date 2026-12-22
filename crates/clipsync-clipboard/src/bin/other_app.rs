//! Plays the other apps on a private pasteboard, with all their bad manners.
//! Tests only.

#[cfg(target_os = "macos")]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match &args[..] {
        ["--play", name] => app::play(name),
        ["--release", name] => app::release(&app::board(name)),
        ["--steal", name] => app::steal(name),
        ["--pasteboard", name, rest @ ..] => app::helper(name, rest),
        _ => panic!("see conformance.rs"),
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
mod app {
    use clipsync_clipboard::{
        conformance::{Act, Content, Did, Steal, World, fingerprint, hear, noise},
        macos::{alarm::Alarm, helper, image, names, now, pace::Input},
    };
    use dispatch2::DispatchQueue;
    use objc2::{
        DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
        rc::{Retained, autoreleasepool},
        runtime::{AnyObject, Bool, Imp, NSObject, NSObjectProtocol, ProtocolObject, Sel},
        sel,
    };
    use objc2_app_kit::{
        NSPasteboard, NSPasteboardContentsOptions, NSPasteboardItem, NSPasteboardItemDataProvider,
        NSPasteboardType, NSPasteboardWriting,
    };
    use objc2_core_foundation::CFRunLoop;
    use objc2_foundation::{NSArray, NSData, NSNotificationCenter, NSString, NSURL};
    use std::{
        cell::RefCell,
        fs::File,
        io::{BufRead, Write},
        sync::{
            Mutex, OnceLock,
            atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
            mpsc,
        },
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

    /// The real helper in a pretended [`World`]. The system never restricts private
    /// pasteboards, and tests must not lock the screen or press keys.
    pub fn helper(name: &str, rest: &[&str]) {
        let world = World::of(name);
        std::thread::sleep(Duration::from_millis(world.slow_start_ms));
        if let Some(ms) = world.die_after_ms {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(ms));
                die();
            });
        }
        let every = match rest {
            ["--every-ms", n] => Some(Duration::from_millis(n.parse().unwrap())),
            _ => None,
        };
        let of = |name: &str| {
            let name = name.to_string();
            move || World::of(&name)
        };
        let (access, input, away) = (of(name), of(name), of(name));
        let user = helper::User {
            input: Box::new(move || hands(&input())),
            away: Box::new(move || away().away),
            // Of its own, or the whole system would hear of it.
            workspace: NSNotificationCenter::new(),
            system: NSNotificationCenter::new(),
        };
        let centers = [user.workspace.clone(), user.system.clone()];
        CENTERS.set(Some(centers));
        std::thread::spawn({
            let world = of(name);
            move || post(&world)
        });
        let pasteboard = board(name);
        meddle(name, &pasteboard);
        let access = Box::new(move |_: &NSPasteboard| access().access);
        helper::run(helper::Setup {
            pasteboard,
            access,
            user,
            every,
        })
    }

    fn hands(w: &World) -> Input {
        let since = |t: Option<Duration>| t.map_or(Duration::ZERO, |t| now().saturating_sub(t));
        let since_click = since(w.clicked);
        let since_press = since(w.pressed).min(since_click);
        Input {
            since_any: since(w.moved).min(since_press),
            since_press,
            since_click,
            command_held: w.command_held,
            button_held: w.button_held,
        }
    }

    thread_local! {
        static CENTERS: RefCell<Option<[Retained<NSNotificationCenter>; 2]>> =
            const { RefCell::new(None) };
    }

    /// Passes on the notifications that a test wants, on the main thread like the
    /// real ones.
    fn post(world: &dyn Fn() -> World) {
        let mut done = 0;
        loop {
            std::thread::sleep(Duration::from_millis(5));
            let (n, name) = world().post;
            if n == std::mem::replace(&mut done, n) {
                continue;
            }
            DispatchQueue::main().exec_async(move || {
                let centers = CENTERS.with_borrow(|c| c.clone().unwrap());
                for c in centers {
                    // SAFETY: nothing goes along that could have the wrong type.
                    unsafe { c.postNotificationName_object(&NSString::from_str(&name), None) };
                }
            });
        }
    }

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
    fn meddle(name: &str, board: &NSPasteboard) {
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
    fn die() -> ! {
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

    fn write_text(board: &NSPasteboard, text: &str) -> bool {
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
                let offered =
                    item.setDataProvider_forTypes(ProtocolObject::from_ref(&*owner), &types);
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
}
