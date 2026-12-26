//! Copies, promises and floods on a private Wayland display, as a test tells it
//! to. It shares no code with the backend, or both could be wrong together.

use clippond_clipboard::{
    conformance::{Act, Content, Did, fingerprint, hear, noise},
    linux::{Display, names},
};
use std::{
    io::{BufRead, Read, Write},
    os::fd::{AsFd, OwnedFd},
    sync::{Arc, Condvar, Mutex, mpsc},
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, QueueHandle, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_callback::{self, WlCallback},
        wl_registry::{self, WlRegistry},
        wl_seat::{self, WlSeat},
    },
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self as device, ExtDataControlDeviceV1 as Device},
    ext_data_control_manager_v1::{self as manager, ExtDataControlManagerV1 as Manager},
    ext_data_control_offer_v1::{self as offer, ExtDataControlOfferV1 as Offer},
    ext_data_control_source_v1::{self as source, ExtDataControlSourceV1 as Source},
};

struct App {
    connection: Connection,
    queue: QueueHandle<Events>,
    manager: Manager,
    device: Device,
    there: Arc<Shared>,
}

type Shared = (Mutex<There>, Condvar);

/// What is on the clipboard, and how many clips there were.
#[derive(Clone, Default)]
struct There {
    count: u64,
    offer: Option<(Offer, Vec<String>)>,
}

/// Listens to the desktop on a thread of its own.
struct Events {
    arriving: Vec<(Offer, Vec<String>)>,
    there: Arc<Shared>,
}

/// What this app has copied, and how long it takes to hand it over. None means
/// for ever.
struct Offered {
    parts: Vec<(String, Arc<Vec<u8>>)>,
    after: Option<Duration>,
}

pub fn play(display: &str) {
    let app = App::open(display);
    let mut lines = std::io::stdin().lock().lines();
    while let Some(act) = hear(&mut lines) {
        let mut did = Did {
            began_ns: clock(),
            ..Did::default()
        };
        did.well = app.perform(act, &mut did);
        if did.done_ns == 0 {
            did.done_ns = clock();
        }
        did.generation = app.there().count;
        let mut out = std::io::stdout().lock();
        writeln!(out, "{}", serde_json::to_string(&did).unwrap()).unwrap();
    }
}

/// Highlights some text and copies nothing.
pub fn select_only(display: &str) {
    let app = App::open(display);
    let source = app.source(vec![(names::TEXT.into(), b"highlighted".to_vec())]);
    app.device.set_primary_selection(Some(&source));
    assert!(app.catch_up());
    println!("done");
    wait_for_the_end();
}

/// Pastes this format and then never reads what comes.
pub fn take_nothing(display: &str, name: &str) {
    let app = App::open(display);
    let (_keep, to) = std::io::pipe().unwrap();
    let (offer, _) = app.there().offer.expect("something to paste");
    offer.receive(name.into(), to.as_fd());
    assert!(app.catch_up());
    println!("done");
    wait_for_the_end();
}

fn wait_for_the_end() {
    let _ = std::io::stdin().read(&mut [0]);
}

/// The one that the engine's trace events use.
fn clock() -> u64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
}

fn bytes(c: Content) -> Vec<u8> {
    match c {
        Content::Text(t) => t.into_bytes(),
        Content::Noise { bytes, seed } => noise(bytes, seed),
        Content::Png { width, height } => png(width, height),
        Content::Tiff { .. } => panic!("nobody here would convert it"),
    }
}

/// The header of a PNG and as much after it as a photo has. Nobody unpacks it.
fn png(width: usize, height: usize) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    out.extend((width as u32).to_be_bytes());
    out.extend((height as u32).to_be_bytes());
    out.extend(noise(width * height * 2, 1));
    out
}

impl App {
    fn open(display: &str) -> Self {
        let socket = Display::Private(display.into()).connect().unwrap();
        let connection = Connection::from_socket(socket).unwrap();
        let (globals, mut events) = registry_queue_init::<Events>(&connection).unwrap();
        let queue = events.handle();
        let manager: Manager = globals.bind(&queue, 1..=1, ()).unwrap();
        let seat: WlSeat = globals.bind(&queue, 1..=1, ()).unwrap();
        let device = manager.get_data_device(&seat, &queue, ());
        let there = Arc::<Shared>::default();
        let mut state = Events {
            arriving: Vec::new(),
            there: there.clone(),
        };
        events.roundtrip(&mut state).unwrap();
        std::thread::spawn(move || while events.blocking_dispatch(&mut state).is_ok() {});
        Self {
            connection,
            queue,
            manager,
            device,
            there,
        }
    }

    fn there(&self) -> There {
        self.there.0.lock().unwrap().clone()
    }

    /// Waits until [`Self::there`] is what the desktop has right now.
    fn catch_up(&self) -> bool {
        let (tell, done) = mpsc::channel();
        self.connection.display().sync(&self.queue, tell);
        self.connection.flush().is_ok() && done.recv().is_ok()
    }

    fn source(&self, parts: Vec<(String, Vec<u8>)>) -> Source {
        let parts = parts.into_iter().map(|(n, b)| (n, Arc::new(b))).collect();
        self.offer(Offered {
            parts,
            after: Some(Duration::ZERO),
        })
    }

    fn offer(&self, what: Offered) -> Source {
        let names: Vec<_> = what.parts.iter().map(|(n, _)| n.clone()).collect();
        let source = self.manager.create_data_source(&self.queue, what);
        for name in names {
            source.offer(name);
        }
        source
    }

    /// The clipboard is this, or nothing, when it returns.
    fn set(&self, source: Option<&Source>) -> bool {
        self.device.set_selection(source);
        self.catch_up()
    }

    fn set_text(&self, text: &str) -> bool {
        let text = (names::TEXT.to_string(), text.as_bytes().to_vec());
        self.set(Some(&self.source(vec![text])))
    }

    /// Goes on until the time is up or something else is on the clipboard.
    fn paste(&self, there: &There, name: &str, end: Instant) -> Option<Vec<u8>> {
        let (offer, names) = there.offer.as_ref()?;
        if !names.iter().any(|n| n == name) {
            return None;
        }
        let (mut from, to) = std::io::pipe().unwrap();
        offer.receive(name.into(), to.as_fd());
        drop(to);
        self.connection.flush().ok()?;
        let mut all = Vec::new();
        let mut part = vec![0; 1 << 20];
        loop {
            while !readable(&from) {
                if Instant::now() > end || self.there().count != there.count {
                    return None;
                }
            }
            match from.read(&mut part).ok()? {
                0 => return Some(all),
                n => all.extend_from_slice(&part[..n]),
            }
        }
    }

    /// Waits until this finds something in what is on the clipboard.
    fn wait<T>(&self, within_ms: u64, f: impl Fn(&There, Instant) -> Option<T>) -> Option<T> {
        let end = Instant::now() + Duration::from_millis(within_ms);
        loop {
            let there = self.there();
            if let Some(found) = f(&there, end) {
                return Some(found);
            }
            let (now, changed) = &*self.there;
            let left = end.saturating_duration_since(Instant::now());
            let same = |now: &mut There| now.count == there.count;
            let waited = changed.wait_timeout_while(now.lock().unwrap(), left, same);
            if waited.unwrap().1.timed_out() {
                return None;
            }
        }
    }

    fn perform(&self, act: Act, did: &mut Did) -> bool {
        match act {
            Act::Copy { gap_ms, what } => {
                // Made before the clock starts.
                let what = what.into_iter().map(|(n, c)| (n, bytes(c))).collect();
                let source = self.source(what);
                did.began_ns = clock();
                if gap_ms > 0 {
                    self.set(None);
                    std::thread::sleep(Duration::from_millis(gap_ms));
                }
                self.set(Some(&source))
            }
            Act::CopyInSteps { step_ms, what } => {
                // Names can't be added to a clip here, so each step is another.
                let mut so_far = Vec::new();
                self.set(None);
                what.into_iter().all(|(name, c)| {
                    std::thread::sleep(Duration::from_millis(step_ms));
                    so_far.push((name, bytes(c)));
                    self.set(Some(&self.source(so_far.clone())))
                })
            }
            Act::CopyFiles(paths) => {
                let link = |p: &String| format!("file://{}\r\n", p.replace(' ', "%20"));
                let links: String = paths.iter().map(link).collect();
                self.set(Some(
                    &self.source(vec![(names::URI_LIST.into(), links.into_bytes())]),
                ))
            }
            Act::Promise {
                names,
                after_ms,
                mark: None,
            } => {
                let promised = Arc::new(b"promised".to_vec());
                let parts = names.into_iter().map(|n| (n, promised.clone())).collect();
                let after = after_ms.map(Duration::from_millis);
                self.set(Some(&self.offer(Offered { parts, after })))
            }
            // Names can't be added to a clip here.
            Act::Promise { .. } => false,
            Act::Flood { every_ms, times } => {
                let start = Instant::now();
                (1..=times).all(|i| {
                    let due = Duration::from_millis(every_ms * i);
                    std::thread::sleep(due.saturating_sub(start.elapsed()));
                    let done = self.set_text(&format!("flood {i}"));
                    did.done_ns = clock();
                    done
                })
            }
            Act::RewriteNext { within_ms } => {
                let ours = self.wait(within_ms, |there, end| {
                    self.paste(there, names::CLIP_ID, end)?;
                    self.paste(there, names::TEXT, end)
                });
                ours.is_some_and(|t| self.set_text(&String::from_utf8(t).unwrap().to_uppercase()))
            }
            Act::AwaitText { text, within_ms } => {
                let found = |there: &There, end: Instant| {
                    // Even with no time left to wait, it may be there.
                    let end = end.max(Instant::now() + Duration::from_millis(100));
                    let found = self.paste(there, names::TEXT, end)?;
                    (found == text.as_bytes()).then_some(())
                };
                self.wait(within_ms, found).is_some()
            }
            Act::Contents => {
                self.catch_up();
                let there = self.there();
                let names = there.offer.iter().flat_map(|(_, names)| names);
                let end = Instant::now() + Duration::from_secs(5);
                for n in names {
                    let b = self.paste(&there, n, end).unwrap_or_default();
                    did.contents.push((n.clone(), b.len(), fingerprint(&b)));
                }
                true
            }
        }
    }
}

/// Whether there is something to read, or will be within a moment.
fn readable(from: &impl AsFd) -> bool {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    let moment = Timespec {
        tv_sec: 0,
        tv_nsec: 5_000_000,
    };
    poll(&mut [PollFd::new(from, PollFlags::IN)], Some(&moment)).is_ok_and(|n| n > 0)
}

fn hand_over(to: OwnedFd, content: &[u8], after: Option<Duration>) {
    match after {
        Some(d) => std::thread::sleep(d),
        None => loop {
            std::thread::park();
        },
    }
    // Whoever asked may have given up.
    let _ = std::fs::File::from(to).write_all(content);
}

impl Dispatch<Device, ()> for Events {
    fn event(
        state: &mut Self,
        _: &Device,
        event: device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            device::Event::DataOffer { id } => state.arriving.push((id, Vec::new())),
            device::Event::Selection { id } => {
                let place = |id| state.arriving.iter().position(|(o, _)| *o == id);
                let offer = id.and_then(place).map(|i| state.arriving.swap_remove(i));
                let mut there = state.there.0.lock().unwrap();
                there.count += 1;
                if let Some((old, _)) = std::mem::replace(&mut there.offer, offer) {
                    old.destroy();
                }
                state.there.1.notify_all();
            }
            device::Event::PrimarySelection { id: Some(id) } => {
                state.arriving.retain(|(o, _)| *o != id);
                id.destroy();
            }
            _ => {}
        }
    }
    event_created_child!(Events, Device, [device::EVT_DATA_OFFER_OPCODE => (Offer, ())]);
}

impl Dispatch<Offer, ()> for Events {
    fn event(
        state: &mut Self,
        offer: &Offer,
        event: offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let offers = &mut state.arriving;
        if let offer::Event::Offer { mime_type } = event
            && let Some((_, names)) = offers.iter_mut().find(|(o, _)| o == offer)
        {
            names.push(mime_type);
        }
    }
}

impl Dispatch<Source, Offered> for Events {
    fn event(
        _: &mut Self,
        source: &Source,
        event: source::Event,
        what: &Offered,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let source::Event::Send { mime_type, fd } = event else {
            // Something else was copied.
            return source.destroy();
        };
        let part = what.parts.iter().find(|(n, _)| *n == mime_type);
        let (_, content) = part.expect("only what was offered");
        let (content, after) = (content.clone(), what.after);
        std::thread::spawn(move || hand_over(fd, &content, after));
    }
}

impl Dispatch<WlCallback, mpsc::Sender<()>> for Events {
    fn event(
        _: &mut Self,
        _: &WlCallback,
        _: wl_callback::Event,
        tell: &mpsc::Sender<()>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // Whoever waits for this does so right now.
        tell.send(()).unwrap();
    }
}

/// Things that say nothing we need.
macro_rules! ignore {
    ($($thing:ty, $event:ty, $data:ty;)*) => {$(
        impl Dispatch<$thing, $data> for Events {
            fn event(
                _: &mut Self,
                _: &$thing,
                _: $event,
                _: &$data,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }
    )*};
}
ignore! {
    Manager, manager::Event, ();
    WlSeat, wl_seat::Event, ();
    WlRegistry, wl_registry::Event, GlobalListContents;
}
