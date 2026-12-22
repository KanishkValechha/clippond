//! Ties the clipboard, the paired devices and the user interface together.

use crate::{
    api::{
        ClipKind, Command, Device, Event, LastClip, Nearby, NotSent, Notice, NoticeKind,
        PairingAttempt, PairingError, PairingOffer, Stage, View,
    },
    clip::{self, ClipMeta, Current, OutClip, Stamp, SyncState, Told, Verdict},
    clock::{Clock, trace_ns},
    discovery::{self, Advert, Near, Signals, Spot},
    door::{Door, Place},
    identity::{DeviceId, Identity},
    link::{self, Greeted, Latch, Link, Receipt},
    lock,
    members::{Change, Members, Names, Roster, parse_addrs},
    net::{self, BoxFuture, BoxIo, Listener, Net, PathAddr, PathClass},
    pairing::{self, Offer, PairLink, PairSide},
    peer::Peer,
    store::{Settings, Store},
    tls::{self, Tls, Trust},
    wire::{self, Leaving, Msg, Refusal},
};
use bytes::Bytes;
use clipsync_clipboard::{
    self as clipboard, Access, Activity, ClipData, ClipId, Clipboard, Format, Generation, Limits,
    ReadError, Snapshot, WriteOutcome,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    future::Future,
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    runtime::Handle,
    sync::{Notify, broadcast, mpsc, watch},
    task::{AbortHandle, JoinSet},
    time::{Instant, sleep, sleep_until, timeout},
};
use tokio_rustls::{LazyConfigAcceptor, TlsConnector};

const DEVICES: &str = "devices.json";
const SETTINGS: &str = "settings.json";
const LAST_CLIP: &str = "last-clip.json";
/// Devices that one other added or removed are listed one by one up to here.
/// The rest are counted, so that a flood hides nothing.
const MAX_ALIKE: usize = 4;
/// What discovery may have us remember. Anybody on the network can feed it.
const MAX_FOUND: usize = 64;
const MAX_FOUND_ADDRS: usize = 8;
const FOUND_FOR_MS: u64 = 10 * 60 * 1000;
/// Not running for this long means that what waits to be read may be old.
const STOPPED_MS: u64 = 5000;
/// Between tries to list our own addresses, once that has failed.
const ADDRS_RETRY: Duration = Duration::from_secs(5);
/// RTF often carries whole images that the HTML beside it only links to.
const MAX_RTF: usize = 1 << 20;
const PREVIEW_CHARS: usize = 200;
/// How much of a text is looked at for the preview and the kind of clip.
const START: usize = 4096;

/// Where mDNS runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mdns {
    Off,
    On,
    LoopbackOnly,
}

/// Every interval and limit. See "Staying honest" in docs/DESIGN.md.
#[derive(Clone, Debug)]
pub struct Timings {
    /// An accepted connection must finish its handshake and greeting by then.
    pub handshake: Duration,
    /// The same for one we dial, including connecting.
    pub dial: Duration,
    /// Waits after the first, second and later failures. The last one repeats.
    pub retry: Vec<Duration>,
    /// How long after losing a device to start a fresh attempt every
    /// `eager_every`, beside those still waiting for an answer. Zero for never,
    /// which is also what happens on battery.
    pub eager_for: Duration,
    pub eager_every: Duration,
    pub spare_retry: Duration,
    /// Silence before asking for proof of life.
    pub ping_every: Duration,
    pub ping_every_on_battery: Duration,
    pub ping_timeout: Duration,
    /// The limit when a clip was just sent or the user is looking.
    pub send_timeout: Duration,
    /// An answer this late is worth telling the user about.
    pub overdue: Duration,
    /// An answer this late sends the clip again on another connection.
    pub hedge: Duration,
    /// How long a large transfer may make no progress.
    pub stall: Duration,
    /// How long after losing contact to say "Reconnecting".
    pub reconnecting: Duration,
    /// A connection that lasted this long was a working one.
    pub settled: Duration,
    /// How long a closing connection may take to say its last words.
    pub linger: Duration,
    /// How long after "Get last clip" its answer still counts.
    pub asked_for: Duration,
}

impl Default for Timings {
    fn default() -> Self {
        let ms = Duration::from_millis;
        Self {
            handshake: ms(5000),
            dial: ms(3000),
            retry: [250, 500, 1000, 2000, 5000, 10_000].map(ms).to_vec(),
            eager_for: ms(30_000),
            eager_every: ms(1000),
            spare_retry: ms(30_000),
            ping_every: ms(3000),
            ping_every_on_battery: ms(15_000),
            ping_timeout: ms(2000),
            send_timeout: ms(1500),
            overdue: ms(600),
            hedge: ms(300),
            stall: ms(5000),
            reconnecting: ms(20_000),
            settled: ms(5000),
            linger: ms(1000),
            asked_for: ms(60_000),
        }
    }
}

impl Timings {
    pub(crate) fn retry_after(&self, failures: u32) -> Duration {
        let at = (failures.max(1) as usize - 1).min(self.retry.len().saturating_sub(1));
        self.retry
            .get(at)
            .copied()
            .unwrap_or(Duration::from_secs(10))
    }
}

pub struct Config {
    /// The profile folder.
    pub dir: PathBuf,
    /// Overrides the name in the settings.
    pub name: Option<String>,
    pub platform: String,
    /// Port 0 picks the port used last time, or any free one.
    pub listen: SocketAddr,
    /// Replaces the detected addresses.
    pub advertise: Option<Vec<PathAddr>>,
    /// Tried for every paired device.
    pub extra_peers: Vec<PathAddr>,
    pub mdns: Mdns,
    pub timings: Timings,
    pub clipboard: Arc<dyn Clipboard>,
    pub net: Arc<dyn Net>,
    pub clock: Arc<dyn Clock>,
    /// Run clipboard jobs without a thread of their own, and begin each write
    /// after this long. Only for tests that pause the clock, where a second
    /// thread would make time jump.
    pub inline_clipboard: Option<Duration>,
}

/// The whole application apart from its screens. Cheap to clone.
#[derive(Clone)]
pub struct Engine {
    core: Arc<Core>,
    commands: mpsc::UnboundedSender<Command>,
}

impl Engine {
    pub async fn start(config: Config) -> io::Result<Engine> {
        let store = Store::open(&config.dir)?;
        let identity = Identity::load_or_create(&store.key_path())?;
        let members: Members = store.load(DEVICES, Members::default)?;
        let settings: Settings = store.load(SETTINGS, Settings::after_damage)?;
        let mut sync = SyncState::new(identity.id);
        // Without it we only know less about what is on the clipboard. Whatever
        // the others hold may then replace it, so an error need not stop us.
        sync.recall(store.load(LAST_CLIP, || None).unwrap_or_default());
        let trust = Arc::new(Trust::default());
        let members = Roster::new(members, trust.clone());
        let mut session = [0; 8];
        getrandom::fill(&mut session).expect("the system has randomness");

        let first = View {
            me: identity.id,
            name: String::new(),
            paused: settings.paused,
            clipboard: config.clipboard.access(),
            port: None,
            network_refused: false,
            devices: Vec::new(),
            last: None,
            pairing: None,
            attempt: None,
            nearby: Vec::new(),
            notices: Vec::new(),
        };
        let boot_ms = config.clock.boot_ms();
        sync.look_again(boot_ms);
        let core = Arc::new(Core {
            me: identity.id,
            session: u64::from_le_bytes(session),
            platform: config.platform,
            timings: config.timings,
            tls: Tls::new(&identity, trust),
            store,
            saving: Mutex::new(()),
            saving_clip: Mutex::new(()),
            unsaved: Notify::new(),
            unsaved_details: Notify::new(),
            unsaved_clip: Notify::new(),
            save_failed: AtomicBool::new(false),
            net: config.net,
            clock: config.clock,
            clipboard: config.clipboard,
            inline_clipboard: config.inline_clipboard,
            jobs: Jobs::default(),
            activity: Mutex::new(None),
            listen: config.listen,
            advertise: config.advertise,
            extra_peers: config.extra_peers,
            mdns: config.mdns,
            runtime: Handle::current(),
            port: Mutex::new(None),
            addrs: Mutex::default(),
            addrs_unknown: Notify::new(),
            found: Mutex::default(),
            nearby: Mutex::default(),
            network_refused: AtomicBool::new(false),
            discovery: Signals::new(),
            paused: AtomicBool::new(settings.paused),
            resting: AtomicBool::new(false),
            running: Mutex::new(Running {
                at: boot_ms,
                stops: 0,
            }),
            on_battery: AtomicBool::new(false),
            sync: Mutex::new(sync),
            members,
            settings: Mutex::new(settings),
            peers: Mutex::default(),
            ui: Mutex::new(Ui {
                name: config.name,
                access: first.clipboard.clone(),
                notices: Vec::new(),
                next_notice: 1,
                pairing: None,
                attempt: None,
                joining: None,
                last: None,
            }),
            dirty: Notify::new(),
            view: watch::Sender::new(Arc::new(first)),
            events: broadcast::Sender::new(1024),
            numbers: AtomicU64::new(1),
            door: Door::default(),
            stop: Arc::new(Latch::new()),
            stopping: Latch::new(),
            stopped: Latch::new(),
        });

        let listener = core.bind().await.ok();
        core.now_listening(listener.as_deref().map(Listener::port));
        core.spawn(accept_loop(core.clone(), listener));

        if core.inline_clipboard.is_none() {
            let c = core.clone();
            std::thread::Builder::new()
                .name("clipboard".into())
                .spawn(move || c.clipboard_thread())?;
        }
        let weak = Arc::downgrade(&core);
        core.clipboard.subscribe(Box::new(move |e| {
            if let Some(core) = weak.upgrade() {
                core.clipboard_event(e);
            }
        }));

        let ids: Vec<_> = core.members.read().active().map(|(id, _)| id).collect();
        for id in ids {
            core.look_after(id);
        }
        core.publish();
        core.spawn(view_loop(core.clone()));
        core.spawn(sleep_loop(core.clone()));
        core.spawn(pulse_loop(core.clone()));
        core.spawn(network_loop(core.clone()));
        core.spawn(addrs_loop(core.clone()));
        core.spawn(save_loop(core.clone()));
        core.spawn(save_clip_loop(core.clone()));
        if core.mdns != Mdns::Off {
            core.spawn(discovery::run(core.clone(), core.mdns, discovery::PORT));
        }
        let (commands, mut inbox) = mpsc::unbounded_channel();
        let c = core.clone();
        core.spawn(async move {
            while let Some(command) = inbox.recv().await {
                c.obey(command).await;
            }
        });
        Ok(Engine { core, commands })
    }

    /// Never blocks, and works from any thread.
    pub fn send(&self, command: Command) {
        // Fails only after shutting down, when there is nothing left to do.
        let _ = self.commands.send(command);
    }

    pub fn view(&self) -> watch::Receiver<Arc<View>> {
        self.core.view.subscribe()
    }

    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.core.events.subscribe()
    }

    /// The same as [`Command::WillSleep`]. Resolves when the others have heard
    /// it, or after a second, so the computer can be kept awake for so long.
    pub async fn go_to_sleep(&self) {
        let links = self.core.rest();
        let heard = async {
            for l in links {
                l.ended.wait().await;
            }
        };
        let _ = timeout(Duration::from_secs(1), heard).await;
    }

    /// Resolves when `Shutdown` begins, whoever asked for it.
    pub async fn stopping(&self) {
        self.core.stopping.wait().await;
    }

    /// Resolves after `Shutdown` has said goodbye to every device.
    pub async fn stopped(&self) {
        self.core.stopped.wait().await;
    }

    /// Where discovery hands over what it found. `addrs` replaces what it said
    /// before about the device with this `discovery_id`, and an empty list
    /// means it has gone. Unknown devices are remembered in case they pair.
    ///
    /// Everything is forgotten after ten minutes, so repeat what is still true
    /// at least every five.
    pub fn discovered(&self, discovery_id: &str, addrs: Vec<PathAddr>) {
        self.core.discovered(discovery_id, addrs);
    }
}

struct Ui {
    /// From the command line, until the user picks another.
    name: Option<String>,
    access: Access,
    notices: Vec<Kept>,
    next_notice: u64,
    pairing: Option<Pairing>,
    attempt: Option<PairingAttempt>,
    joining: Option<AbortHandle>,
    /// Kept between views, since it never changes for one clip.
    last: Option<(ClipId, u64, LastClip)>,
}

struct Kept {
    notice: Notice,
    /// Whose doing it was, and whether it added or removed a device. None for
    /// what must never be lost in a crowd.
    crowd: Option<(DeviceId, bool)>,
}

/// What discovery said about one device.
struct Found {
    addrs: Vec<PathAddr>,
    at_ms: u64,
}

/// The open pairing window.
struct Pairing {
    offer: Arc<Mutex<Offer>>,
    expires_at_ms: u64,
    closed: Arc<Latch>,
    renewal: AbortHandle,
}

impl Drop for Pairing {
    fn drop(&mut self) {
        self.renewal.abort();
        // Ends an exchange that is under way.
        self.closed.set();
    }
}

/// What the clipboard thread still has to do. Only the newest of each kind
/// matters, so there is no queue.
#[derive(Default)]
struct Jobs {
    todo: Mutex<Todo>,
    ready: Condvar,
}

#[derive(Default)]
struct Todo {
    changed: Option<Noticed>,
    write: Option<WriteJob>,
    activity: Option<Activity>,
    stop: bool,
}

/// A copy that already has its place in the order, but was not read yet.
struct Noticed {
    snapshot: Snapshot,
    id: ClipId,
    at_ns: u64,
    at_ms: u64,
}

struct WriteJob {
    meta: ClipMeta,
    peer: Arc<Peer>,
    receipt: Receipt,
}

struct Running {
    /// When we last knew that we were, by the boot clock.
    at: u64,
    /// How often we were not, since the start.
    stops: u64,
}

/// Lock order: a peer's own state comes before anything here, and nothing here
/// is held while taking another lock, except `ui` before an `Offer` and `peers`
/// before `members`.
pub(crate) struct Core {
    pub me: DeviceId,
    session: u64,
    platform: String,
    pub timings: Timings,
    pub tls: Tls,
    store: Store,
    saving: Mutex<()>,
    saving_clip: Mutex<()>,
    unsaved: Notify,
    /// Something changed that can wait.
    unsaved_details: Notify,
    unsaved_clip: Notify,
    save_failed: AtomicBool,
    pub net: Arc<dyn Net>,
    pub clock: Arc<dyn Clock>,
    clipboard: Arc<dyn Clipboard>,
    inline_clipboard: Option<Duration>,
    jobs: Jobs,
    activity: Mutex<Option<Activity>>,
    listen: SocketAddr,
    advertise: Option<Vec<PathAddr>>,
    extra_peers: Vec<PathAddr>,
    mdns: Mdns,
    runtime: Handle,
    port: Mutex<Option<u16>>,
    addrs: Mutex<Vec<PathAddr>>,
    /// The system could not list them.
    addrs_unknown: Notify,
    /// Addresses from discovery, by discovery ID.
    found: Mutex<HashMap<String, Found>>,
    /// Devices showing a pairing window, by discovery ID.
    nearby: Mutex<Vec<Near>>,
    network_refused: AtomicBool,
    pub discovery: Signals,
    paused: AtomicBool,
    /// The computer is going to sleep or the app is quitting. Nothing is
    /// dialled or accepted.
    resting: AtomicBool,
    running: Mutex<Running>,
    on_battery: AtomicBool,
    pub sync: Mutex<SyncState>,
    members: Roster,
    settings: Mutex<Settings>,
    peers: Mutex<BTreeMap<DeviceId, Arc<Peer>>>,
    ui: Mutex<Ui>,
    pub dirty: Notify,
    view: watch::Sender<Arc<View>>,
    events: broadcast::Sender<Event>,
    numbers: AtomicU64,
    pub door: Door,
    pub stop: Arc<Latch>,
    stopping: Latch,
    stopped: Latch,
}

// What peers use

impl Core {
    /// Runs `f` until it ends or the engine stops.
    pub fn spawn(&self, f: impl Future<Output = ()> + Send + 'static) -> AbortHandle {
        let stop = self.stop.clone();
        let task = async move {
            tokio::select! {
                () = f => {}
                () = stop.wait() => {}
            }
        };
        self.runtime.spawn(task).abort_handle()
    }

    pub fn next_number(&self) -> u64 {
        self.numbers.fetch_add(1, Relaxed)
    }
    pub fn is_paused(&self) -> bool {
        self.paused.load(Relaxed)
    }
    pub fn is_asleep(&self) -> bool {
        self.resting.load(Relaxed)
    }
    pub fn ping_every(&self) -> Duration {
        let t = &self.timings;
        if self.on_battery.load(Relaxed) {
            t.ping_every_on_battery
        } else {
            t.ping_every
        }
    }
    pub fn eager_for(&self) -> Duration {
        if self.on_battery.load(Relaxed) {
            Duration::ZERO
        } else {
            self.timings.eager_for
        }
    }
    /// The time by the shared clock, and what we hold, if `with_clip`.
    pub fn time_and_clip(&self, with_clip: bool) -> (u64, Option<wire::ClipState>) {
        let (now, wall) = (self.clock.boot_ms(), self.clock.wall_ms());
        let mut s = lock(&self.sync);
        s.observe(wall, now, wall);
        (
            s.clock_ms(now),
            with_clip.then(|| Told::to_wire(s.told(now), self.is_paused(), s.is_looking(now))),
        )
    }
    /// Another device told us the time. Call without holding a peer's state.
    pub fn told_the_time(&self, ms: u64) {
        let (now, wall) = (self.clock.boot_ms(), self.clock.wall_ms());
        let moved = lock(&self.sync).observe(ms, now, wall);
        if moved {
            self.unsaved_clip.notify_one();
            // By the new time our clip may be later than what others chose.
            for p in self.everyone() {
                p.clip_changed(self);
            }
        }
    }

    /// A stamp from another device is a time too. If it is ahead of our clock,
    /// ours is slow, or a copy made here a moment later would count as older.
    /// Call without holding a peer's state.
    pub fn believed(&self, stamp: Stamp) -> Stamp {
        self.told_the_time(stamp.ms);
        lock(&self.sync).believed(stamp, self.clock.boot_ms())
    }
    pub fn told_of(&self, c: &wire::ClipState) -> Option<Told> {
        let t = Told::from_wire(c)?;
        Some(Told {
            stamp: self.believed(t.stamp),
            ..t
        })
    }

    /// How often we have not been running for a while, whether the whole
    /// computer slept or only this process was stopped. Whatever began before
    /// the latest of those may be as old as that, so nobody reads it any more.
    ///
    /// Counted under a lock. Many threads go on at once, and the first to look
    /// must not hide the gap from the rest.
    pub fn stops(&self) -> u64 {
        let mut r = lock(&self.running);
        let now = self.clock.boot_ms();
        let stopped = now.saturating_sub(r.at) > STOPPED_MS;
        r.at = r.at.max(now);
        let stops = r.stops + u64::from(stopped);
        r.stops = stops;
        drop(r);
        if stopped {
            self.start_over();
        }
        stops
    }

    pub fn emit(&self, e: Event) {
        // Fails only when nobody is listening.
        let _ = self.events.send(e);
    }
    pub fn trace(&self, clip: ClipId, stage: Stage, peer: Option<DeviceId>) {
        self.emit(Event::Trace {
            clip,
            stage,
            peer,
            at_ns: trace_ns(),
        });
    }

    pub fn addrs_of(&self, id: &DeviceId) -> Vec<PathAddr> {
        let Some(mut out) = self.members.read().get(id).map(|m| m.addrs.clone()) else {
            return Vec::new();
        };
        out.extend(self.found_of(id));
        out.retain(|a| self.may_dial(a));
        // These come from the user, who may point wherever they like.
        out.extend(&self.extra_peers);
        out.sort();
        out.dedup();
        out
    }

    /// Where discovery says it is.
    pub fn found_of(&self, id: &DeviceId) -> Vec<PathAddr> {
        let Some(id) = self.members.read().get(id).map(|m| m.discovery_id.clone()) else {
            return Vec::new();
        };
        let now = self.clock.boot_ms();
        let found = lock(&self.found);
        let fresh = found
            .get(&id)
            .filter(|f| now.saturating_sub(f.at_ms) < FOUND_FOR_MS);
        fresh.map(|f| f.addrs.clone()).unwrap_or_default()
    }

    /// Judges an address that somebody else supplied.
    fn may_dial(&self, a: &PathAddr) -> bool {
        // Listening or looking on loopback only means the others are on this
        // computer too.
        let here = self.listen.ip().is_loopback() || self.mdns == Mdns::LoopbackOnly;
        (here && a.addr.ip().is_loopback()) || net::is_elsewhere(a.addr.ip())
    }

    pub fn hello(&self, bulk: bool, vpn: bool) -> wire::Hello {
        let s = self.status();
        let (clock_ms, clip) = self.time_and_clip(true);
        wire::Hello {
            minor: wire::MINOR,
            name: s.name,
            platform: self.platform.clone(),
            features: Vec::new(),
            addrs: s.addrs,
            discovery_id: self.discovery_id(),
            bulk,
            paused: s.paused,
            clip,
            clock_ms,
            session: self.session,
            vpn,
        }
    }

    pub fn members_wire(&self) -> wire::Members {
        self.members.read().to_wire()
    }

    /// What others may have: the current clip, if it is on the clipboard here
    /// and may leave.
    pub fn to_share(&self) -> Option<(Current, Arc<OutClip>)> {
        let s = lock(&self.sync);
        let c = s.shown()?;
        Some((c.clone(), c.clip.clone()?))
    }

    /// `clip` ready to send, with its age at this moment.
    pub fn clip_frame(&self, clip: &OutClip) -> Bytes {
        let now = self.clock.boot_ms();
        let current = lock(&self.sync).current.clone();
        // If it has been replaced, the other side will hear of that next.
        let age = current
            .filter(|c| c.id == clip.meta.id)
            .map_or(u64::MAX, |c| c.age_ms(now));
        let inline = clip.meta.is_small().then(|| clip::join(&clip.data));
        wire::encode(Msg::Clip(clip.meta.to_wire(age, inline))).freeze()
    }

    pub fn is_receiving(&self, id: &ClipId) -> bool {
        self.everyone()
            .iter()
            .any(|p| p.is_receiving(id, self.timings.stall))
    }

    /// The user of another device asked for our clip, however old it is.
    pub fn wants_ours(&self) {
        if self.is_paused() {
            return;
        }
        lock(&self.sync).copy_again(self.clock.wall_ms(), self.clock.boot_ms());
        self.clip_changed();
    }

    /// Has every connection look at what is on the clipboard now.
    fn clip_changed(&self) {
        for p in self.everyone() {
            p.clip_changed(self);
        }
        self.unsaved_clip.notify_one();
        self.dirty.notify_one();
    }

    /// Takes in what a device says about itself.
    pub fn learn(
        self: &Arc<Self>,
        id: &DeviceId,
        name: &str,
        addrs: &[String],
        more: Option<(&str, &str)>,
    ) {
        let changed = self.members.change(|members| {
            let Some(before) = members.get(id).cloned() else {
                return false;
            };
            members.rename(id, name);
            let m = members.list.get_mut(id).expect("just seen");
            let addrs = parse_addrs(addrs);
            if !addrs.is_empty() {
                m.addrs = addrs;
            }
            if let Some((platform, discovery_id)) = more {
                m.platform = wire::clean_name(platform);
                m.discovery_id = discovery_id.chars().take(64).collect();
            }
            *m != before
        });
        if changed {
            // It could change all day, and says it again whenever it connects.
            self.unsaved_details.notify_one();
            self.dirty.notify_one();
        }
    }

    // Clips coming in

    /// Judges an announced clip, and answers if it is not needed.
    pub fn wanted(&self, peer: &Peer, to: &Receipt, meta: &ClipMeta, age_ms: u64) -> bool {
        if self.is_paused() {
            peer.decline(self, to, Verdict::No(Refusal::Paused));
            return false;
        }
        let verdict = lock(&self.sync).offer(meta, self.clock.boot_ms(), age_ms);
        if verdict != Verdict::Take {
            // It may have given ours a new name or stamp.
            self.unsaved_clip.notify_one();
            peer.decline(self, to, verdict);
        }
        verdict == Verdict::Take
    }

    /// All of a clip is here. `data` is None if it did not match its hash.
    pub fn arrived(
        self: &Arc<Self>,
        peer: &Arc<Peer>,
        to: Receipt,
        meta: ClipMeta,
        copied_at: u64,
        data: Option<ClipData>,
    ) {
        // Removed while it was being checked.
        if peer.gone.is_set() {
            return;
        }
        let Some(data) = data else {
            return peer.decline(self, &to, Verdict::No(Refusal::Damaged));
        };
        if self.is_paused() {
            return peer.decline(self, &to, Verdict::No(Refusal::Paused));
        }
        let now = self.clock.boot_ms();
        let age = now.saturating_sub(copied_at);
        // Decided under one lock, so that two arriving together can't mix.
        let verdict = lock(&self.sync).accept(meta.clone(), data, now, age);
        if verdict == Verdict::Take {
            self.trace(meta.id, Stage::Received, Some(peer.id));
            self.write_soon(WriteJob {
                meta,
                peer: peer.clone(),
                receipt: to.clone(),
            });
        }
        peer.decline(self, &to, verdict);
        self.clip_changed();
    }

    // The device list

    pub fn members_in(self: &Arc<Self>, from: &Peer, theirs: &wire::Members) {
        let merged = self.members.change(|m| {
            // Removed while this was on its way, so it has no say any more.
            let by = m.get(&from.id)?.shown();
            let root = m.root_of(&from.id);
            let before = m.list.clone();
            let changes = m.merge(self.me, from.id, theirs);
            if changes == [Change::IWasRemoved] {
                // What others were removed for still holds if we pair again.
                m.list.retain(|_, d| d.removed);
            }
            (m.list != before).then_some((changes, by, root, before))
        });
        let Some((changes, by, root, before)) = merged else {
            return;
        };
        for c in changes {
            match c {
                Change::Added(device, name) => {
                    let kind = NoticeKind::DeviceAdded {
                        device,
                        name,
                        by: Some(by.clone()),
                        by_id: Some(from.id),
                    };
                    self.notice(kind, Some((root, true)));
                    self.look_after(device);
                }
                Change::Removed(device, name) => {
                    // Losing a device that the user paired here must be seen.
                    let by_hand = before
                        .get(&device)
                        .is_some_and(|m| m.introduced_by.is_none());
                    let kind = NoticeKind::DeviceRemoved {
                        device,
                        name,
                        by: Some(by.clone()),
                        by_id: Some(from.id),
                    };
                    self.notice(kind, (!by_hand).then_some((root, false)));
                    self.let_go(device);
                }
                Change::IWasRemoved => {
                    self.notice(NoticeKind::RemovedByOther { name: by.clone() }, None);
                    for p in self.everyone() {
                        self.let_go(p.id);
                    }
                }
            }
        }
        self.save();
        self.tell_members(Some(from.id));
        self.dirty.notify_one();
    }

    fn tell_members(&self, except: Option<DeviceId>) {
        let m = Msg::Members(self.members_wire());
        for p in self.everyone() {
            if Some(p.id) != except {
                p.send_to_best(self, m.clone());
            }
        }
    }

    fn look_after(self: &Arc<Self>, id: DeviceId) {
        let mut peers = lock(&self.peers);
        // It may have been removed again already, by somebody else's list.
        if self.members.read().get(&id).is_none() {
            return;
        }
        let peer = Peer::new(self, id);
        let old = peers.insert(id, peer.clone());
        drop(peers);
        if let Some(old) = old {
            old.retire();
        }
        self.spawn(peer.supervise(self.clone()));
    }

    fn let_go(&self, id: DeviceId) {
        let gone = {
            let mut peers = lock(&self.peers);
            if self.members.read().get(&id).is_some() {
                return;
            }
            peers.remove(&id)
        };
        self.door.forget(&id);
        if let Some(p) = gone {
            // Hearing the new list is how it learns that it was removed.
            p.farewell(
                self,
                Leaving::Removed,
                Some(Msg::Members(self.members_wire())),
            );
        }
    }

    fn everyone(&self) -> Vec<Arc<Peer>> {
        lock(&self.peers).values().cloned().collect()
    }
}

// The clipboard

impl Core {
    fn clipboard_event(self: &Arc<Self>, e: clipboard::Event) {
        match e {
            clipboard::Event::Changed(s) => self.noticed(s),
            clipboard::Event::Current(s) => {
                let (now, wall) = (self.clock.boot_ms(), self.clock.wall_ms());
                let waited = lock(&self.sync).found(s.generation, s.own_clip, s.empty, wall, now);
                self.unsaved_clip.notify_one();
                self.clip_changed();
                if waited {
                    for p in self.everyone() {
                        p.greet_again(self);
                    }
                }
            }
            clipboard::Event::AccessChanged(a) => {
                lock(&self.ui).access = a;
                self.dirty.notify_one();
            }
        }
    }

    /// Something was copied. From now on it counts, however long the app takes to
    /// hand it over.
    fn noticed(self: &Arc<Self>, snapshot: Snapshot) {
        let (g, flags) = (snapshot.generation, snapshot.flags);
        lock(&self.sync).noticed(g, snapshot.empty);
        let ours = snapshot
            .own_clip
            .is_some_and(|id| lock(&self.sync).is_ours(&id, g));
        if ours {
            // It may be one that we had given up.
            return self.unsaved_clip.notify_one();
        }
        if flags.transient || flags.auto_generated {
            return lock(&self.sync).changed(g);
        }
        let at_ms = self.clock.boot_ms();
        let copied_at = at_ms.saturating_sub(millis(snapshot.age_at_most));
        let id = {
            let mut sync = lock(&self.sync);
            let id = sync.notice(Some(g), self.clock.wall_ms(), at_ms, copied_at);
            if let Some(marker) = snapshot.own_clip {
                sync.fetched(marker);
                // After a restart nothing else says when that was.
                self.unsaved_clip.notify_one();
            }
            id
        };
        let n = Noticed {
            snapshot,
            id,
            at_ns: trace_ns(),
            at_ms,
        };
        if self.inline_clipboard.is_some() {
            return self.careful(|| self.changed(n));
        }
        lock(&self.jobs.todo).changed = Some(n);
        self.jobs.ready.notify_one();
    }

    /// The clipboard belongs to other people's code, down to the app that owns
    /// the data. If that panics, the next copy should still work.
    fn careful(&self, job: impl FnOnce()) {
        if catch_unwind(AssertUnwindSafe(job)).is_err() {
            self.notice(NoticeKind::ClipboardFailed, None);
        }
    }

    fn write_soon(self: &Arc<Self>, job: WriteJob) {
        if let Some(after) = self.inline_clipboard {
            if after.is_zero() {
                return self.careful(|| self.write(job));
            }
            let me = self.clone();
            self.spawn(async move {
                tokio::time::sleep(after).await;
                me.careful(|| me.write(job));
            });
            return;
        }
        let skipped = lock(&self.jobs.todo).write.replace(job);
        self.jobs.ready.notify_one();
        if let Some(j) = skipped {
            self.not_written(&j, Refusal::Older);
        }
    }

    /// The clipboard's own thread. Its calls can block for seconds.
    fn clipboard_thread(self: Arc<Self>) {
        loop {
            let mut todo = lock(&self.jobs.todo);
            let (changed, write, activity) = loop {
                if todo.stop {
                    return;
                }
                if let Some(c) = todo.changed.take() {
                    break (Some(c), None, None);
                }
                // After a pause, this is what finds the user's own copies. A
                // write before it would only find out that it came too late.
                if let Some(a) = todo.activity.take() {
                    break (None, None, Some(a));
                }
                if let Some(w) = todo.write.take() {
                    break (None, Some(w), None);
                }
                todo = self
                    .jobs
                    .ready
                    .wait(todo)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            };
            drop(todo);
            self.careful(|| {
                if let Some(c) = changed {
                    self.changed(c);
                }
                if let Some(w) = write {
                    self.write(w);
                }
                if let Some(a) = activity {
                    self.clipboard.set_activity(a);
                }
            });
        }
    }

    /// A copy often holds the same thing in several forms, and some of them only
    /// describe it. What the app lists first says nothing about that.
    ///
    /// - Real plain text counts for most. A spreadsheet cell comes with an image
    ///   of itself. Blank text next to an image is only where the image stood.
    /// - But an image copied from a web page can come with its address, once as
    ///   an address and once as text. Then the image counts.
    /// - HTML and RTF never decide. "Copy image" in a browser brings HTML that
    ///   points to it.
    fn read_what_counts(&self, s: &Snapshot) -> Result<ClipData, ReadError> {
        use Format::*;
        let has = |f| s.formats.contains(&f);
        let read = |want: &[Format]| self.clipboard.read(s.generation, want, Limits::default());
        let image_counts = has(Png)
            && match has(Text).then(|| read(&[Text])) {
                None | Some(Err(ReadError::Gone)) => true,
                Some(Err(e)) => return Err(e),
                Some(Ok(d)) => {
                    let text = d.get(Text).map_or(&b""[..], |b| b.trim_ascii());
                    is_blank(text) || has(Url) && clipboard::is_web_address(text)
                }
            };
        // In the order of what matters, in case not everything fits.
        if image_counts {
            read(&[Png, Html, Text, Url])
        } else {
            read(&[Text, Url, Html, Rtf])
        }
    }

    fn changed(self: &Arc<Self>, n: Noticed) {
        let s = &n.snapshot;
        // It already counts as a copy that stays here. Say why, if we know.
        let keep_here = |why: Option<NotSent>| {
            if let Some(why) = why {
                self.notice(NoticeKind::NotSent { why }, None);
            }
            self.clip_changed();
        };
        if self.is_paused() || s.flags.concealed || s.flags.apple_remote {
            return keep_here(None);
        }
        if s.formats.contains(&Format::Files) {
            return keep_here(Some(NotSent::Files));
        }
        if s.formats.is_empty() {
            // Cleared. Nobody may be given what was there before.
            return keep_here(None);
        }
        let mut data = match self.read_what_counts(s) {
            Ok(d) => d,
            Err(ReadError::TooLarge) => return keep_here(Some(NotSent::TooLarge)),
            Err(ReadError::TimedOut) => return keep_here(Some(NotSent::AppDidNotAnswer)),
            // If it changed, another event is on its way.
            Err(ReadError::Changed | ReadError::Denied | ReadError::Gone) => {
                return keep_here(None);
            }
        };
        // Somebody may want to copy a few spaces, but only if nothing better was
        // on offer. An address is only worth something if there is no text.
        let better = s.formats.contains(&Format::Png) || data.get(Format::Url).is_some();
        let has_text = data
            .get(Format::Text)
            .is_some_and(|t| !is_blank(t) || !t.is_empty() && !better && !holds_a_place(t));
        data.parts
            .retain(|(f, _)| *f != if has_text { Format::Url } else { Format::Text });
        for (f, _) in data.parts.iter_mut().filter(|(f, _)| *f == Format::Url) {
            *f = Format::Text;
        }
        clipboard::normalise(&mut data);
        // Leave out what the other side would refuse.
        data.parts.retain(|(f, b)| match f {
            Format::Text | Format::Html => std::str::from_utf8(b).is_ok(),
            Format::Rtf => b.len() <= MAX_RTF,
            Format::Png => clipboard::png_is_reasonable(b),
            Format::Files | Format::Url => false,
        });
        if data.is_empty() {
            return keep_here(None);
        }
        if data.len() as u64 > wire::CLIP_MAX {
            return keep_here(Some(NotSent::TooLarge));
        }
        let (clip, looping) = {
            let mut sync = lock(&self.sync);
            let was = sync.breaker_tripped();
            let input_at = s.since_input.map(|d| n.at_ms.saturating_sub(millis(d)));
            let clip = sync.read(n.id, data, self.clock.boot_ms(), input_at);
            (clip, !was && sync.breaker_tripped())
        };
        if looping {
            self.notice(
                NoticeKind::NotSent {
                    why: NotSent::RewriteLoop,
                },
                None,
            );
        }
        if let Some(clip) = clip {
            let id = clip.meta.id;
            self.emit(Event::Trace {
                clip: id,
                stage: Stage::Noticed,
                peer: None,
                at_ns: n.at_ns,
            });
            self.trace(id, Stage::Read, None);
        }
        self.clip_changed();
    }

    fn write(&self, job: WriteJob) {
        let id = job.meta.id;
        if job.peer.gone.is_set() {
            return lock(&self.sync).not_written(&id);
        }
        if self.is_paused() {
            return self.not_written(&job, Refusal::Paused);
        }
        let (data, expected) = {
            let mut s = lock(&self.sync);
            let expected = s.begin_write(&id);
            let clip = s.current.as_ref().and_then(|c| c.clip.clone());
            match (clip, expected) {
                (Some(c), Some(e)) => (c.data.clone(), e),
                _ => {
                    // An earlier attempt that we had given up may have worked.
                    let there = s.shown().is_some_and(|c| c.id == id);
                    drop(s);
                    if there {
                        return job.peer.decline(self, &job.receipt, Verdict::Have);
                    }
                    return self.not_written(&job, Refusal::Older);
                }
            }
        };
        match self.put(&data, id, expected) {
            Ok(WriteOutcome::Written(g)) => {
                let still = lock(&self.sync).written(id, g, self.clock.boot_ms());
                self.trace(id, Stage::Written, Some(job.peer.id));
                self.unsaved_clip.notify_one();
                let verdict = if still {
                    Verdict::Have
                } else {
                    Verdict::No(Refusal::Older)
                };
                job.peer.decline(self, &job.receipt, verdict);
            }
            // The user copied something meanwhile, and theirs wins.
            Ok(WriteOutcome::Superseded) => self.not_written(&job, Refusal::Older),
            Err(_) => {
                lock(&self.sync).gave_up(&id);
                self.not_written(&job, Refusal::Clipboard);
            }
        }
        self.dirty.notify_one();
    }

    fn put(
        &self,
        data: &ClipData,
        id: ClipId,
        expected: Generation,
    ) -> Result<WriteOutcome, clipboard::WriteError> {
        let write = || self.clipboard.write(data, id, expected);
        catch_unwind(AssertUnwindSafe(write)).unwrap_or_else(|_| {
            self.notice(NoticeKind::ClipboardFailed, None);
            Err(clipboard::WriteError("it panicked".into()))
        })
    }

    fn not_written(&self, job: &WriteJob, why: Refusal) {
        lock(&self.sync).not_written(&job.meta.id);
        job.peer.decline(self, &job.receipt, Verdict::No(why));
    }

    /// How closely to watch the clipboard depends on who could receive a copy.
    fn update_activity(&self) {
        // Held to the end, so that the clipboard hears of every pause and of its
        // end in the right order. `found` comes only after both.
        let mut last = lock(&self.activity);
        let a = if self.is_paused() {
            Activity::Paused
        } else if self.everyone().iter().any(|p| p.is_connected()) {
            Activity::Active
        } else {
            Activity::Background
        };
        if last.replace(a) == Some(a) {
            return;
        }
        if self.inline_clipboard.is_some() {
            return self.clipboard.set_activity(a);
        }
        let mut todo = lock(&self.jobs.todo);
        if a == Activity::Paused {
            // At once, because this ends a read that is under way. Then once more
            // in its turn, in case that thread is just passing on an older one.
            self.clipboard.set_activity(a);
        }
        todo.activity = Some(a);
        drop(todo);
        self.jobs.ready.notify_one();
    }
}

/// Stands in text for something that is no text, such as a picture.
const PLACEHOLDER: char = '\u{fffc}';

fn holds_a_place(text: &[u8]) -> bool {
    std::str::from_utf8(text).is_ok_and(|t| t.contains(PLACEHOLDER))
}

/// Whether there is nothing to read in it.
fn is_blank(text: &[u8]) -> bool {
    let empty = |c: char| c.is_whitespace() || c == PLACEHOLDER;
    std::str::from_utf8(text).is_ok_and(|t| t.chars().all(empty))
}

// Commands and settings

impl Core {
    async fn obey(self: &Arc<Self>, c: Command) {
        match c {
            Command::StartPairing => self.open_pairing(None),
            Command::StopPairing => {
                let closed = lock(&self.ui).pairing.take();
                drop(closed);
            }
            Command::PairWithLink { link } => {
                let me = self.clone();
                self.join(async move { me.join_by_link(&link).await });
            }
            Command::PairWithCode { target, code } => {
                let me = self.clone();
                self.join(async move { me.join_by_code(&target, &code).await });
            }
            Command::CancelPairing => {
                let mut ui = lock(&self.ui);
                if let Some(t) = ui.joining.take() {
                    t.abort();
                }
                ui.attempt = None;
            }
            Command::RemoveDevice {
                device,
                and_introduced,
            } => self.remove(device, and_introduced),
            Command::GetLastClip { device } => {
                let peer = lock(&self.peers).get(&device).cloned();
                if let Some(p) = peer {
                    p.ask_for_last(self);
                }
            }
            Command::SetPaused { paused } => self.set_paused(paused),
            Command::SetName { name } => {
                lock(&self.settings).name = name.map(|n| wire::clean_name(&n));
                lock(&self.ui).name = None;
                self.save();
                self.tell_status();
            }
            Command::Probe => self.kick_all(false, Some(self.timings.send_timeout)),
            Command::NetworkChanged => self.network_changed(),
            Command::WillSleep => drop(self.rest()),
            Command::DidWake => self.woke(),
            Command::OnBattery { on_battery } => {
                self.on_battery.store(on_battery, Relaxed);
                self.kick_all(false, None);
            }
            Command::DismissNotice { id } => {
                lock(&self.ui).notices.retain(|n| n.notice.id != id);
            }
            Command::Shutdown => self.shut_down().await,
        }
        self.dirty.notify_one();
    }

    fn set_paused(self: &Arc<Self>, paused: bool) {
        if self.is_paused() == paused {
            return;
        }
        if !paused {
            // Whatever the user copied or cleared meanwhile has to be found
            // first, or an older clip could take its place.
            lock(&self.sync).look_again(self.clock.boot_ms());
        }
        self.paused.store(paused, Relaxed);
        lock(&self.settings).paused = paused;
        self.save();
        if paused {
            self.tell_status();
        }
        for p in self.everyone() {
            if paused {
                p.pause(self);
            } else {
                p.greet_again(self);
            }
        }
        self.update_activity();
    }

    fn remove(self: &Arc<Self>, id: DeviceId, and_introduced: bool) {
        let removed = self.members.change(|m| {
            let name = m.get(&id)?.shown();
            let more = if and_introduced {
                m.introduced_through(&id)
            } else {
                Vec::new()
            };
            m.remove(&id);
            for i in &more {
                m.remove(i);
            }
            Some((name, more))
        });
        let Some((name, more)) = removed else { return };
        self.save();
        self.let_go(id);
        let kind = |device, name| NoticeKind::DeviceRemoved {
            device,
            name,
            by: None,
            by_id: None,
        };
        self.notice(kind(id, name), None);
        for i in more {
            let name = self
                .members
                .read()
                .list
                .get(&i)
                .map(|m| m.shown())
                .unwrap_or_default();
            self.let_go(i);
            self.notice(kind(i, name), Some((self.me, false)));
        }
        self.tell_members(None);
    }

    async fn shut_down(&self) {
        self.stopping.set();
        self.resting.store(true, Relaxed);
        lock(&self.ui).pairing = None;
        self.discovery.quit.set();
        let links: Vec<_> = self
            .everyone()
            .iter()
            .flat_map(|p| p.farewell(self, Leaving::Quitting, None))
            .collect();
        // The others hang up as soon as they hear it.
        let _ = timeout(Duration::from_millis(500), async {
            for l in links {
                l.ended.wait().await;
            }
            if self.mdns != Mdns::Off {
                self.discovery.over.wait().await;
            }
        })
        .await;
        self.save_now();
        self.save_clip();
        self.publish();
        lock(&self.jobs.todo).stop = true;
        self.jobs.ready.notify_one();
        self.stopped.set();
        self.stop.set();
    }

    /// Says that we are going to sleep, and gives the connections that end now.
    fn rest(&self) -> Vec<Arc<Link>> {
        self.resting.store(true, Relaxed);
        let all = self.everyone();
        let links = all
            .iter()
            .flat_map(|p| p.farewell(self, Leaving::Sleeping, None))
            .collect();
        self.dirty.notify_one();
        links
    }

    fn woke(&self) {
        lock(&self.running).stops += 1;
        self.start_over();
    }

    /// Makes every connection anew.
    fn start_over(&self) {
        self.resting.store(false, Relaxed);
        self.find_addrs();
        self.discovery.look.notify_one();
        for p in self.everyone() {
            p.drop_links();
            p.kick(self, true, None);
        }
    }

    fn network_changed(&self) {
        self.find_addrs();
        self.discovery.look.notify_one();
        self.kick_all(true, Some(self.timings.send_timeout));
    }

    fn kick_all(&self, fresh: bool, probe: Option<Duration>) {
        for p in self.everyone() {
            p.kick(self, fresh, probe);
        }
    }

    pub fn discovered(&self, discovery_id: &str, addrs: Vec<PathAddr>) {
        if discovery_id.is_empty() || discovery_id.len() > 64 {
            return;
        }
        let mut addrs = addrs;
        addrs.retain(|a| self.may_dial(a));
        addrs.truncate(MAX_FOUND_ADDRS);
        let now = self.clock.boot_ms();
        let known: HashMap<_, _> = {
            let m = self.members.read();
            m.active()
                .map(|(id, m)| (m.discovery_id.clone(), id))
                .collect()
        };
        let news = {
            let mut found = lock(&self.found);
            found.retain(|_, f| now.saturating_sub(f.at_ms) < FOUND_FOR_MS);
            let old = found.remove(discovery_id);
            let had = |a| old.as_ref().is_some_and(|f| f.addrs.contains(a));
            let news = addrs.iter().any(|a| !had(a));
            if !addrs.is_empty() {
                found.insert(discovery_id.to_string(), Found { addrs, at_ms: now });
            }
            let strangers = || found.iter().filter(|(d, _)| !known.contains_key(*d));
            if strangers().count() > MAX_FOUND {
                let first = strangers()
                    .min_by_key(|(_, f)| f.at_ms)
                    .map(|(d, _)| d.clone());
                found.remove(&first.expect("there are many"));
            }
            news
        };
        let id = known.get(discovery_id);
        let peer = id.and_then(|id| lock(&self.peers).get(id).cloned());
        if let Some(p) = peer.filter(|_| news) {
            p.found();
        }
    }

    pub fn watch(&self) -> watch::Receiver<Arc<View>> {
        self.view.subscribe()
    }

    /// Of every paired device.
    pub fn discovery_ids(&self) -> HashSet<String> {
        self.members
            .read()
            .active()
            .map(|(_, m)| m.discovery_id.clone())
            .collect()
    }

    pub fn discovery_id(&self) -> String {
        lock(&self.settings).discovery_id.clone()
    }

    /// Returns whether that is news.
    pub fn set_network_refused(&self, refused: bool) {
        if self.network_refused.swap(refused, Relaxed) != refused {
            self.dirty.notify_one();
        }
    }

    pub fn set_nearby(&self, new: Vec<Near>) -> bool {
        let mut nearby = lock(&self.nearby);
        let changed = *nearby != new;
        if changed {
            *nearby = new;
            self.dirty.notify_one();
        }
        changed
    }

    /// What discovery says about us on this interface. Only addresses in its
    /// network, as nobody there should believe any other.
    pub fn advert(&self, here: &Spot) -> Advert {
        let own = |ip: Ipv4Addr| lock(&self.port).map(|p| (ip, p).into());
        let addrs: Vec<SocketAddr> = match (&self.advertise, self.listen.ip()) {
            (Some(all), _) => all.iter().map(|a| a.addr).collect(),
            // Listening on every IPv6 address takes IPv4 too.
            (None, l) if l.is_unspecified() => own(here.ip).into_iter().collect(),
            (None, IpAddr::V4(l)) => own(l).into_iter().collect(),
            (None, IpAddr::V6(_)) => Vec::new(),
        };
        let mut near: Vec<_> = addrs
            .iter()
            .filter_map(|a| match a.ip() {
                IpAddr::V4(ip) if here.has(ip) => Some((ip, a.port())),
                _ => None,
            })
            .collect();
        // The records have room for one port.
        let port = near.first().map_or(0, |(_, p)| *p);
        near.retain(|(_, p)| *p == port);
        let name = self.name();
        let shown = lock(&self.ui).pairing.is_some();
        Advert {
            id: self.discovery_id(),
            port,
            ips: near
                .iter()
                .map(|(ip, _)| *ip)
                .take(discovery::MAX_ADDRS)
                .collect(),
            shown: shown.then(|| (name, wire::clean_name(&self.platform))),
        }
    }

    fn name(&self) -> String {
        if let Some(n) = &lock(&self.ui).name {
            return wire::clean_name(n);
        }
        let chosen = lock(&self.settings).name.clone();
        chosen.unwrap_or_else(|| wire::clean_name(&computer_name()))
    }

    fn status(&self) -> wire::Status {
        wire::Status {
            paused: self.is_paused(),
            name: self.name(),
            addrs: lock(&self.addrs).iter().map(PathAddr::to_string).collect(),
        }
    }

    fn tell_status(&self) {
        let m = Msg::Status(self.status());
        for p in self.everyone() {
            p.send_to_best(self, m.clone());
        }
    }

    /// Notices stay until the user dismisses them. Those of one `crowd` are
    /// combined once there are many.
    fn notice(&self, kind: NoticeKind, crowd: Option<(DeviceId, bool)>) {
        let mut guard = lock(&self.ui);
        let ui = &mut *guard;
        let mut others = 0;
        // Saying the same thing twice helps nobody.
        ui.notices.retain(|n| {
            let same = n.notice.kind == kind;
            others += if same { n.notice.others } else { 0 };
            !same
        });
        if crowd.is_some() {
            let alike = |n: &Kept| n.crowd == crowd;
            if ui.notices.iter().filter(|n| alike(n)).count() >= MAX_ALIKE {
                let at = ui.notices.iter().rposition(alike).expect("just counted");
                others += ui.notices.remove(at).notice.others + 1;
            }
        }
        let id = ui.next_notice;
        ui.next_notice += 1;
        let notice = Notice {
            id,
            at_ms: self.clock.wall_ms(),
            kind,
            others,
        };
        ui.notices.push(Kept { notice, crowd });
        drop(guard);
        self.dirty.notify_one();
    }

    /// Has the newest state written soon, for as long as that takes.
    fn save(&self) {
        self.unsaved.notify_one();
    }

    /// Waits for the disk. False if it failed, which the user is told.
    fn save_now(&self) -> bool {
        // Held throughout, so that an older copy can't be written last.
        let _one_at_a_time = lock(&self.saving);
        let members = self.members.read().clone();
        let settings = lock(&self.settings).clone();
        let devices = self.store.save(DEVICES, &members);
        let saved = self.store.save(SETTINGS, &settings).and(devices).is_ok();
        let failed_before = self.save_failed.swap(!saved, Relaxed);
        if saved && failed_before {
            lock(&self.ui)
                .notices
                .retain(|n| n.notice.kind != NoticeKind::NotSaved);
            self.dirty.notify_one();
        } else if !saved && !failed_before {
            self.notice(NoticeKind::NotSaved, None);
        }
        saved
    }

    /// Notes which clip of ours is on the clipboard, in case we crash. That is
    /// all it is for, as the clipboard doesn't outlive the computer either. So
    /// it need not wait for the disk, and a failure is not worth telling.
    fn save_clip(&self) {
        let _one_at_a_time = lock(&self.saving_clip);
        let clip = lock(&self.sync).to_remember(self.clock.wall_ms(), self.clock.boot_ms());
        let _ = self.store.save_unsynced(LAST_CLIP, &clip);
    }
}

/// The computer's own name, as people would write it.
fn computer_name() -> String {
    #[cfg(unix)]
    {
        let mut buf = [0u8; 256];
        // SAFETY: the buffer is valid for its whole length, and the last byte
        // stays zero because it is not offered.
        let r = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len() - 1) };
        if r == 0 {
            let end = buf.iter().position(|b| *b == 0).unwrap_or(0);
            let host = String::from_utf8_lossy(&buf[..end]);
            return host.trim_end_matches(".local").replace('-', " ");
        }
    }
    String::new()
}

// Pairing

/// The engine's side of a pairing.
struct Side(Arc<Core>);

impl PairSide for Side {
    fn id(&self) -> DeviceId {
        self.0.me
    }

    fn info_for(&self, peer: &DeviceId) -> Option<wire::PairInfo> {
        let core = &self.0;
        let s = core.status();
        let discovery_id = core.discovery_id();
        let m = core.members.read();
        m.has_room(peer).then(|| wire::PairInfo {
            name: s.name,
            platform: core.platform.clone(),
            addrs: s.addrs,
            discovery_id,
            your_epoch: m.next_epoch(peer),
        })
    }

    fn commit<'a>(&'a self, peer: DeviceId, info: &'a wire::PairInfo) -> BoxFuture<'a, bool> {
        let (core, info) = (self.0.clone(), info.clone());
        // On a thread that may wait for the disk.
        let done = self
            .0
            .runtime
            .spawn_blocking(move || core.add_paired(peer, &info));
        Box::pin(async { done.await.unwrap_or(false) })
    }
}

impl Core {
    /// Adds a device the user has just paired. False if there is no room.
    fn add_paired(self: &Arc<Self>, id: DeviceId, info: &wire::PairInfo) -> bool {
        let name = self.members.change(|m| {
            m.pair(id, info)
                .then(|| m.get(&id).map(|m| m.shown()).unwrap_or_default())
        });
        let Some(name) = name else { return false };
        if !self.save_now() {
            self.save();
        }
        self.look_after(id);
        self.notice(
            NoticeKind::DeviceAdded {
                device: id,
                name,
                by: None,
                by_id: None,
            },
            None,
        );
        self.tell_members(Some(id));
        true
    }

    /// Opens the pairing window, or renews what it shows. A window that has
    /// been closed stays closed.
    fn open_pairing(self: &Arc<Self>, renew: Option<&Arc<Mutex<Offer>>>) {
        let now = self.clock.boot_ms();
        let mut ui = lock(&self.ui);
        let offer = match (renew, &ui.pairing) {
            (None, _) => Offer::new(now),
            (Some(old), Some(p)) if Arc::ptr_eq(old, &p.offer) => lock(old).renew(now),
            _ => return,
        };
        let offer = Arc::new(Mutex::new(offer));
        let (me, mine) = (self.clone(), offer.clone());
        let renewal = self.spawn(async move {
            let expires = now + pairing::OFFER_MS;
            // The offer goes by the boot clock, and this timer stops in sleep.
            while let left @ 1.. = expires.saturating_sub(me.clock.boot_ms()) {
                sleep(Duration::from_millis(left.min(5000))).await;
            }
            me.open_pairing(Some(&mine));
        });
        let expires_at_ms = self.clock.wall_ms() + pairing::OFFER_MS;
        match &mut ui.pairing {
            // The window is still the same one, so nothing under way ends.
            Some(p) if renew.is_some() => {
                p.offer = offer;
                p.expires_at_ms = expires_at_ms;
                std::mem::replace(&mut p.renewal, renewal).abort();
            }
            window => {
                let closed = Arc::new(Latch::new());
                *window = Some(Pairing {
                    offer,
                    expires_at_ms,
                    closed,
                    renewal,
                });
            }
        }
        drop(ui);
        self.dirty.notify_one();
    }

    /// Replaces the attempt this device had under way, if any.
    fn join(
        self: &Arc<Self>,
        attempt: impl Future<Output = Result<DeviceId, PairingError>> + Send + 'static,
    ) {
        let mut ui = lock(&self.ui);
        if let Some(old) = ui.joining.take() {
            old.abort();
        }
        ui.attempt = Some(PairingAttempt::Connecting);
        let me = self.clone();
        ui.joining = Some(self.spawn(async move {
            let done = match attempt.await {
                Ok(device) => {
                    let name = me.members.read().get(&device).map(|m| m.shown());
                    PairingAttempt::Paired {
                        device,
                        name: name.unwrap_or_default(),
                    }
                }
                Err(why) => PairingAttempt::Failed { why },
            };
            lock(&me.ui).attempt = Some(done);
            me.dirty.notify_one();
        }));
    }

    async fn join_by_link(self: &Arc<Self>, link: &str) -> Result<DeviceId, PairingError> {
        let link: PairLink = link.parse()?;
        if link.key == self.me {
            return Err(PairingError::ThisDevice);
        }
        let to = link
            .addrs
            .iter()
            .filter(|a| self.may_dial(a))
            .map(|a| a.addr)
            .collect();
        let stream = self.reach_host(to, Some(link.key)).await?;
        pairing::join_with_link(stream, &Side(self.clone()), &link).await
    }

    async fn join_by_code(
        self: &Arc<Self>,
        target: &str,
        code: &str,
    ) -> Result<DeviceId, PairingError> {
        let to: Vec<Vec<SocketAddr>> = if let Some(id) = target.strip_prefix(discovery::KEY) {
            let dialled = |from: &Vec<PathAddr>| {
                from.iter()
                    .filter(|a| self.may_dial(a))
                    .map(|a| a.addr)
                    .collect()
            };
            let nearby = lock(&self.nearby);
            let near = nearby.iter().find(|n| n.id == id);
            near.into_iter()
                .flat_map(|n| &n.addrs)
                .map(dialled)
                .collect()
        } else if let Ok(a) = target.parse::<PathAddr>() {
            vec![vec![a.addr]]
        } else {
            match tokio::net::lookup_host(target).await {
                Ok(found) => vec![found.collect()],
                Err(_) => return Err(PairingError::Unreachable),
            }
        };
        // Not all at once, or a liar who copied the ID and answers faster would
        // have the right code fail each time.
        let mut reached = Err(PairingError::Unreachable);
        for from_one in to {
            reached = self.reach_host(from_one, None).await;
            if !matches!(reached, Err(PairingError::Unreachable)) {
                break;
            }
        }
        let stream = reached?;
        // Once only. Every call gives whoever answers a guess at the code.
        pairing::join_with_code(stream, &Side(self.clone()), code).await
    }

    /// Dials every address at once and keeps the first that answers.
    async fn reach_host(
        &self,
        to: Vec<SocketAddr>,
        key: Option<DeviceId>,
    ) -> Result<tokio_rustls::client::TlsStream<BoxIo>, PairingError> {
        let config = self.tls.client_pair(key);
        let mut all = JoinSet::new();
        for addr in to {
            let (net, tls) = (self.net.clone(), TlsConnector::from(config.clone()));
            all.spawn(async move {
                let io = net
                    .dial(addr)
                    .await
                    .map_err(|_| PairingError::Unreachable)?;
                tls.connect(tls::server_name(), io).await.map_err(|e| {
                    use rustls::{AlertDescription::NoApplicationProtocol, Error};
                    match e.get_ref().and_then(|e| e.downcast_ref()) {
                        Some(Error::InvalidCertificate(_)) => PairingError::WrongDevice,
                        Some(Error::AlertReceived(NoApplicationProtocol)) => {
                            PairingError::NeedsUpdate
                        }
                        // It hangs up when its pairing screen is closed.
                        _ => PairingError::NotReady,
                    }
                })
            });
        }
        let mut why = PairingError::Unreachable;
        let race = async {
            while let Some(r) = all.join_next().await {
                match r {
                    Ok(Ok(s)) => return Some(s),
                    Ok(Err(e)) if why == PairingError::Unreachable => why = e,
                    _ => {}
                }
            }
            None
        };
        timeout(self.timings.handshake, race)
            .await
            .ok()
            .flatten()
            .ok_or(why)
    }

    async fn host_pairing(self: &Arc<Self>, joiner: Joiner) -> Result<(), Unwelcome> {
        /// However the exchange ends, an offer that was used up has to be
        /// replaced, as there may be another device to add.
        struct Renew(Arc<Core>, Arc<Mutex<Offer>>);
        impl Drop for Renew {
            fn drop(&mut self) {
                if lock(&self.1).is_used() {
                    self.0.open_pairing(Some(&self.1));
                }
                self.0.dirty.notify_one();
            }
        }
        let Joiner {
            stream,
            offer,
            closed,
        } = joiner;
        let _renew = Renew(self.clone(), offer.clone());
        let side = Side(self.clone());
        tokio::select! {
            r = pairing::host(stream, &side, &offer, &*self.clock) => {
                r.map(|_| ()).map_err(|_| Unwelcome::Refused)
            }
            () = closed.wait() => Ok(()),
        }
    }
}

/// Somebody at the pairing window who has yet to prove anything.
struct Joiner {
    stream: tokio_rustls::server::TlsStream<BoxIo>,
    offer: Arc<Mutex<Offer>>,
    closed: Arc<Latch>,
}

// Listening

impl Core {
    async fn bind(&self) -> io::Result<Box<dyn Listener>> {
        // The others remember the port, so a new one is the last resort.
        let saved = lock(&self.settings).port;
        let mut tries = vec![self.listen.port(), saved, 0];
        if tries[0] == 0 {
            tries.remove(0);
        }
        let mut last = io::Error::other("no port to try");
        for port in tries {
            match self.net.listen((self.listen.ip(), port).into()).await {
                Ok(l) => return Ok(l),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn now_listening(self: &Arc<Self>, port: Option<u16>) {
        *lock(&self.port) = port;
        if let Some(p) = port {
            let changed = {
                let mut s = lock(&self.settings);
                std::mem::replace(&mut s.port, p) != p
            };
            if changed {
                self.save();
            }
        }
        self.find_addrs();
        self.dirty.notify_one();
    }

    /// Works out where others can reach us, and tells them if that changed.
    fn find_addrs(&self) {
        let port = *lock(&self.port);
        let new = match (&self.advertise, port) {
            (Some(a), _) => a.clone(),
            (None, None) => Vec::new(),
            // Listening on one address only, so no other would work.
            (None, Some(p)) if !self.listen.ip().is_unspecified() => {
                vec![PathAddr::lan((self.listen.ip(), p).into())]
            }
            (None, Some(p)) => self.net.local_addrs(p).unwrap_or_else(|_| {
                self.addrs_unknown.notify_one();
                // Most likely they are what they were.
                let mut old = lock(&self.addrs).clone();
                old.iter_mut().for_each(|a| a.addr.set_port(p));
                old
            }),
        };
        let changed = {
            let mut a = lock(&self.addrs);
            let changed = *a != new;
            *a = new;
            changed
        };
        if changed {
            self.tell_status();
            // The link on the screen names them.
            self.dirty.notify_one();
        }
    }

    fn accept(self: &Arc<Self>, io: BoxIo, from: SocketAddr) {
        if self.is_asleep() {
            return;
        }
        let Some(place) = self.door.enter(from.ip()) else {
            return;
        };
        let me = self.clone();
        self.spawn(async move {
            let call = async {
                let limit = me.timings.handshake;
                let silent = |_| Err(Unwelcome::Refused);
                match timeout(limit, me.welcome(io, from.ip(), &place))
                    .await
                    .unwrap_or_else(silent)?
                {
                    // Pairing has a limit of its own for each step.
                    Some(joiner) => me.host_pairing(joiner).await,
                    None => Ok(()),
                }
            };
            let done = tokio::select! {
                r = call => r,
                () = place.out.wait() => return,
            };
            match done {
                Ok(()) => place.succeeded(),
                Err(Unwelcome::Left) => {}
                Err(Unwelcome::Refused) => place.misbehaved(),
            }
        });
    }

    /// Lets a device in, or gives back somebody who wants to pair.
    async fn welcome(
        self: &Arc<Self>,
        io: BoxIo,
        from: IpAddr,
        place: &Place,
    ) -> Result<Option<Joiner>, Unwelcome> {
        let stops = self.stops();
        let start = LazyConfigAcceptor::new(rustls::server::Acceptor::default(), io).await?;
        // rustls would let in a caller that names no protocol at all.
        let pairs = start
            .client_hello()
            .alpn()
            .map(|mut a| a.any(|p| p == tls::ALPN_PAIR));
        if pairs.ok_or(Unwelcome::Refused)? {
            place.pairing();
            let open = {
                let ui = lock(&self.ui);
                ui.pairing
                    .as_ref()
                    .map(|p| (p.offer.clone(), p.closed.clone()))
            };
            let (offer, closed) = open.ok_or(Unwelcome::Refused)?;
            let stream = start.into_stream(self.tls.server_pair.clone()).await?;
            return Ok(Some(Joiner {
                stream,
                offer,
                closed,
            }));
        }
        let stream = match start
            .into_stream(self.tls.server_sync.clone())
            .into_fallible()
            .await
        {
            Ok(s) => s,
            Err((e, io)) => {
                hang_up(io).await;
                return Err(e.into());
            }
        };
        let certs = stream.get_ref().1.peer_certificates();
        let id = certs
            .and_then(|c| tls::device_of(c.first()?))
            .ok_or(Unwelcome::Refused)?;
        let peer = lock(&self.peers)
            .get(&id)
            .cloned()
            .ok_or(Unwelcome::Refused)?;

        let (mut frames, mut out) = link::split(stream.into(), peer.heard(self));
        let hello = wire::encode(Msg::Hello(self.hello(false, false)));
        out.write_all(&hello).await?;
        out.flush().await?;
        // A device that dials several addresses drops all but one.
        let theirs = frames.hello().await.map_err(|_| Unwelcome::Left)?;
        let class = if theirs.vpn {
            PathClass::Vpn
        } else {
            PathClass::Lan
        };
        let bulk = theirs.bulk;
        let (greeted, dialled, with) = (true, None, from);
        let greeted = Greeted {
            frames,
            out,
            theirs,
            greeted,
            class,
            dialled,
            with,
            stops,
        };
        peer.adopt(self, greeted, bulk, None);
        Ok(None)
    }
}

/// Why a caller did not get in.
enum Unwelcome {
    /// It hung up. A network that comes and goes looks just the same, so that
    /// is no reason to hold it against anybody.
    Left,
    Refused,
}

impl From<io::Error> for Unwelcome {
    fn from(e: io::Error) -> Self {
        use rustls::Error::AlertReceived;
        let alert = |e: &rustls::Error| matches!(e, AlertReceived(_));
        let said_so = e
            .get_ref()
            .and_then(|e| e.downcast_ref())
            .is_some_and(alert);
        // Only what the other side did wrong comes as invalid data.
        if said_so || e.kind() != io::ErrorKind::InvalidData {
            Self::Left
        } else {
            Self::Refused
        }
    }
}

/// Closing with bytes unread can destroy the alert that says why, so give the
/// other side a moment to read it.
async fn hang_up(mut io: BoxIo) {
    let _ = timeout(Duration::from_millis(500), async {
        io.shutdown().await?;
        let mut rest = [0; 1024];
        while io.read(&mut rest).await? > 0 {}
        io::Result::Ok(())
    })
    .await;
}

async fn accept_loop(core: Arc<Core>, mut listener: Option<Box<dyn Listener>>) {
    loop {
        let Some(l) = &mut listener else {
            sleep(Duration::from_secs(5)).await;
            listener = core.bind().await.ok();
            if let Some(l) = &listener {
                core.now_listening(Some(l.port()));
            }
            continue;
        };
        let mut errors = 0;
        // Running out of files for a moment is no reason to stop listening.
        while errors < 20 {
            match l.accept().await {
                Ok((io, from)) => {
                    errors = 0;
                    core.accept(io, from);
                }
                Err(_) => {
                    errors += 1;
                    sleep(Duration::from_millis(100)).await;
                }
            }
        }
        listener = None;
        core.now_listening(None);
    }
}

/// Notices sleep that the system did not announce, by comparing a clock that
/// stops during sleep with one that does not.
async fn sleep_loop(core: Arc<Core>) {
    const EVERY: Duration = Duration::from_secs(2);
    let mut resting_for = Duration::ZERO;
    loop {
        let (boot, awake) = (core.clock.boot_ms(), Instant::now());
        sleep(EVERY).await;
        let slept = core.clock.boot_ms().saturating_sub(boot) as u128;
        resting_for = if core.is_asleep() {
            resting_for + EVERY
        } else {
            Duration::ZERO
        };
        // The computer may also say it will sleep and then not do it.
        // Before that, `pulse_loop` or the first message to arrive notices.
        if slept > awake.elapsed().as_millis() + 3000 || resting_for > Duration::from_secs(30) {
            resting_for = Duration::ZERO;
            core.woke();
        }
    }
}

/// Shows that we are running, so that a gap can be told from silence.
async fn pulse_loop(core: Arc<Core>) {
    loop {
        sleep(Duration::from_millis(STOPPED_MS / 5)).await;
        core.stops();
    }
}

async fn save_loop(core: Arc<Core>) {
    const RETRY: Duration = Duration::from_secs(5);
    /// What devices say about themselves is saved this often at most.
    const DETAILS: Duration = Duration::from_secs(60);
    let mut last = None::<Instant>;
    loop {
        tokio::select! {
            () = core.unsaved.notified() => {}
            () = async {
                core.unsaved_details.notified().await;
                if let Some(t) = last {
                    sleep_until(t + DETAILS).await;
                }
            } => {}
        }
        loop {
            // On a thread that may wait for the disk.
            let me = core.clone();
            if let Ok(true) = core.runtime.spawn_blocking(move || me.save_now()).await {
                break;
            }
            // Every try writes everything, so a newer change needs no other.
            let _ = timeout(RETRY, core.unsaved.notified()).await;
        }
        last = Some(Instant::now());
    }
}

async fn save_clip_loop(core: Arc<Core>) {
    loop {
        core.unsaved_clip.notified().await;
        let me = core.clone();
        let _ = core.runtime.spawn_blocking(move || me.save_clip()).await;
    }
}

async fn network_loop(core: Arc<Core>) {
    loop {
        core.net.changed().await;
        core.network_changed();
        // Changes come in bursts. What follows is handled as one more.
        sleep(Duration::from_millis(500)).await;
    }
}

/// Asks for our addresses again until there is an answer.
async fn addrs_loop(core: Arc<Core>) {
    loop {
        core.addrs_unknown.notified().await;
        sleep(ADDRS_RETRY).await;
        core.find_addrs();
    }
}

// The view

async fn view_loop(core: Arc<Core>) {
    loop {
        core.dirty.notified().await;
        core.publish();
    }
}

impl Core {
    fn publish(&self) {
        self.update_activity();
        let new = self.look();
        self.view.send_if_modified(|old| {
            let changed = **old != new;
            if changed {
                *old = Arc::new(new);
            }
            changed
        });
    }

    fn look(&self) -> View {
        let peers = self.everyone();
        let members = self.members.read().clone();
        let list = &members.list;
        let device = |p: &Arc<Peer>| {
            let introduced = members.introduced_through(&p.id);
            Some(Device {
                introduced,
                ..p.device(self, list.get(&p.id)?)
            })
        };
        let devices = peers.iter().filter_map(device).collect();
        let mut last = self.last_clip();
        // Whoever copied it sees to it that the others get it.
        if let Some(l) = last.as_mut().filter(|l| l.from.is_none()) {
            l.deliveries = peers
                .iter()
                .filter_map(|p| Some((p.id, p.delivery(&l.id)?)))
                .collect();
        }
        let addrs = lock(&self.addrs).clone();
        let (name, port) = (self.name(), *lock(&self.port));
        let paired = self.discovery_ids();
        let mut names = Names::default();
        for d in list.values().filter(|m| !m.removed) {
            names.add(&d.shown());
        }
        let nearby = lock(&self.nearby)
            .iter()
            .filter(|n| !paired.contains(&n.id))
            .map(|n| Nearby {
                name: names.add(&n.device.name),
                ..n.device.clone()
            })
            .collect();
        let ui = lock(&self.ui);
        View {
            me: self.me,
            name,
            paused: self.is_paused(),
            clipboard: ui.access.clone(),
            port,
            network_refused: self.network_refused.load(Relaxed),
            devices,
            last,
            pairing: ui.pairing.as_ref().map(|p| {
                let offer = lock(&p.offer);
                PairingOffer {
                    link: offer.link(self.me, &addrs, p.expires_at_ms / 1000),
                    code: offer.code(),
                    expires_at_ms: p.expires_at_ms,
                }
            }),
            attempt: ui.attempt.clone(),
            nearby,
            notices: ui.notices.iter().map(|n| n.notice.clone()).collect(),
        }
    }

    fn last_clip(&self) -> Option<LastClip> {
        let (clip, copied_at) = {
            let s = lock(&self.sync);
            let c = s.current.as_ref()?;
            (c.clip.clone()?, c.copied_at.unwrap_or_default())
        };
        let id = clip.meta.id;
        let mut ui = lock(&self.ui);
        if let Some((i, at, last)) = &ui.last
            && (*i, *at) == (id, copied_at)
        {
            return Some(last.clone());
        }
        let age = self.clock.boot_ms().saturating_sub(copied_at);
        let at_ms = self.clock.wall_ms().saturating_sub(age);
        let last = describe(&clip, self.me, at_ms);
        ui.last = Some((id, copied_at, last.clone()));
        Some(last)
    }
}

fn millis(d: Duration) -> u64 {
    d.as_millis().try_into().unwrap_or(u64::MAX)
}

fn describe(clip: &OutClip, me: DeviceId, at_ms: u64) -> LastClip {
    let png = clip.data.get(Format::Png);
    let text = clip
        .data
        .as_text()
        .map(|t| &t[..t.floor_char_boundary(START)]);
    let is_link = text.is_some_and(|t| {
        let t = t.trim();
        (t.starts_with("https://") || t.starts_with("http://")) && !t.contains(char::is_whitespace)
    });
    LastClip {
        id: clip.meta.id,
        kind: match (png, is_link) {
            (Some(_), _) => ClipKind::Image,
            (None, true) => ClipKind::Link,
            (None, false) => ClipKind::Text,
        },
        size: clip.meta.size(),
        dimensions: png.and_then(|b| clipboard::png_size(b)),
        from: (clip.meta.origin != me).then_some(clip.meta.origin),
        at_ms,
        deliveries: Vec::new(),
        // Text can come from anywhere, and must not play tricks on the screen.
        preview: text
            .filter(|_| png.is_none())
            .map(|t| wire::one_line(t).chars().take(PREVIEW_CHARS).collect()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::testing::{MemNet, TestClock, introduce};
    use clipsync_clipboard::fake::FakeClipboard;

    pub fn core(e: &Engine) -> Arc<Core> {
        e.core.clone()
    }

    /// Alpha, which knows beta, and the folders of both.
    pub async fn alpha(net: &MemNet) -> (tempfile::TempDir, Engine, PathBuf) {
        alpha_with(net, |_| {}).await
    }

    pub async fn alpha_with(
        net: &MemNet,
        change: impl FnOnce(&mut Config),
    ) -> (tempfile::TempDir, Engine, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("alpha"), dir.path().join("beta"));
        introduce(&[(&a, "alpha", Vec::new()), (&b, "beta", Vec::new())]).unwrap();
        let mut config = Config {
            dir: a,
            name: None,
            platform: "test".into(),
            listen: ([0, 0, 0, 0], 1).into(),
            advertise: None,
            extra_peers: Vec::new(),
            mdns: Mdns::Off,
            timings: Timings::default(),
            clipboard: Arc::new(FakeClipboard::new()),
            net: net.host(&["10.0.0.1"]),
            clock: TestClock::new(0),
            inline_clipboard: Some(Duration::ZERO),
        };
        change(&mut config);
        (dir, Engine::start(config).await.unwrap(), b)
    }

    /// Which protocol to speak is settled by ALPN alone. A caller that names none
    /// is not one of ours, whatever key it holds.
    #[tokio::test(start_paused = true)]
    async fn a_caller_that_names_no_protocol_is_not_let_in() {
        let net = MemNet::default();
        let (_dir, engine, b) = alpha(&net).await;
        let beta = Identity::load_or_create(&b.join("device.key")).unwrap();
        let host = net.host(&["10.0.0.2"]);
        let tls = Tls::new(&beta, Arc::new(Trust::default()));
        for (named, let_in) in [(true, true), (false, false)] {
            let mut config = (*tls.client_sync(engine.core.me)).clone();
            if !named {
                config.alpn_protocols.clear();
            }
            let io = host.dial(([10, 0, 0, 1], 1).into()).await.unwrap();
            let done = async {
                let c = TlsConnector::from(Arc::new(config));
                let mut s = c.connect(tls::server_name(), io).await?;
                wire::read_frame(&mut s, wire::MAX_FRAME).await
            };
            assert_eq!(done.await.is_ok(), let_in);
        }
    }

    /// Saving waits for the disk, which can take seconds. That must hold up
    /// nothing but the pairing itself.
    #[tokio::test]
    async fn a_slow_disk_during_a_pairing_holds_up_nobody() {
        let (_dir, engine, _) = alpha(&MemNet::default()).await;
        let core = engine.core.clone();
        // As if another save were waiting for the disk.
        let (held, ready) = std::sync::mpsc::channel();
        let slow = std::thread::spawn({
            let core = core.clone();
            move || {
                let _saving = lock(&core.saving);
                held.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(500));
            }
        });
        ready.recv().unwrap();
        let beats = Arc::new(AtomicU64::new(0));
        let heart = tokio::spawn({
            let beats = beats.clone();
            async move {
                loop {
                    sleep(Duration::from_millis(5)).await;
                    beats.fetch_add(1, Relaxed);
                }
            }
        });
        let gamma = Identity::generate().id;
        let info = wire::PairInfo {
            name: "gamma".into(),
            your_epoch: 1,
            ..Default::default()
        };
        assert!(Side(core.clone()).commit(gamma, &info).await);
        assert!(slow.is_finished(), "it did not wait for the disk");
        assert!(beats.load(Relaxed) > 20, "{} beats", beats.load(Relaxed));
        heart.abort();
        assert!(core.members.read().get(&gamma).is_some());
    }

    #[test]
    fn a_preview_is_one_line_with_nothing_hidden_in_it() {
        let me = DeviceId([1; 32]);
        let of = |text: &str| {
            let data = ClipData::text(text);
            let meta = ClipMeta {
                id: clip::new_id(),
                origin: me,
                stamp: Stamp::default(),
                hash: clip::content_hash(&data),
                parts: vec![(Format::Text, text.len() as u64)],
            };
            let last = describe(
                &OutClip {
                    meta,
                    data: data.clone(),
                },
                me,
                0,
            );
            // Only what is shown is cleaned.
            assert_eq!((last.size, data.as_text()), (text.len() as u64, Some(text)));
            (last.kind, last.preview.unwrap())
        };
        for (text, shown) in [
            ("plain text", "plain text"),
            ("  two\r\n\n\tlines  ", "two lines"),
            ("a\u{0}b\u{1b}[31mc\u{7f}\u{9b}d", "ab[31mcd"),
            ("evil\u{202e}gpj.exe\u{2066}\u{200f}", "evilgpj.exe"),
            ("one\u{2028}two\u{85}three\u{a0}four", "one two three four"),
            ("zero\u{200b}width\u{feff}", "zerowidth"),
            ("\u{202e}\n", ""),
            // Emoji and scripts that need the joiners keep them.
            (
                "👩\u{200d}💻 می\u{200c}خواهم ❤\u{fe0f}",
                "👩\u{200d}💻 می\u{200c}خواهم ❤\u{fe0f}",
            ),
        ] {
            assert_eq!(of(text).1, shown, "{text:?}");
        }
        let lines = "ab\n".repeat(1000);
        assert_eq!(of(&lines).1.chars().count(), PREVIEW_CHARS);
        assert_eq!(of(&"👍".repeat(1000)).1.chars().count(), PREVIEW_CHARS);
        // Many blank lines first, and still something to see.
        assert_eq!(of(&format!("{}text", "\n".repeat(700))).1, "text");
        // What it is depends on the clip and not on how it looks.
        assert_eq!(of("https://example.org/a\n").0, ClipKind::Link);
        assert_eq!(of("https://example.org/\u{202e}a b").0, ClipKind::Text);
    }

    /// Or we would tell the others that we can't be reached.
    #[tokio::test(start_paused = true)]
    async fn our_addresses_stay_when_the_system_cannot_list_them() {
        let net = MemNet::default();
        let host = net.host(&["10.0.0.1"]);
        host.set_lost(true);
        let (_dir, engine, _) = alpha_with(&net, |c| c.net = host.clone()).await;
        let addrs = || {
            lock(&engine.core.addrs)
                .iter()
                .map(PathAddr::to_string)
                .collect::<Vec<_>>()
        };
        // It goes on asking.
        sleep(3 * ADDRS_RETRY).await;
        assert!(addrs().is_empty());
        host.set_lost(false);
        sleep(ADDRS_RETRY).await;
        assert_eq!(addrs(), ["10.0.0.1:1"]);

        host.set_lost(true);
        engine.core.network_changed();
        assert_eq!(addrs(), ["10.0.0.1:1"]);
        // The port is one we know, whatever the system says.
        engine.core.now_listening(Some(2));
        assert_eq!(addrs(), ["10.0.0.1:2"]);
    }

    /// Nothing is paired here, so nothing else has the view made again.
    #[tokio::test(start_paused = true)]
    async fn the_link_on_the_screen_has_the_addresses_of_now() {
        for told in [true, false] {
            let net = MemNet::default();
            let host = net.host(&["10.0.0.1"]);
            host.set_lost(true);
            let (_dir, engine, _) = alpha_with(&net, |c| {
                c.net = host.clone();
                std::fs::remove_file(c.dir.join("devices.json")).unwrap();
            })
            .await;
            engine.send(Command::StartPairing);
            sleep(Duration::from_millis(100)).await;
            let shown = || {
                let link = engine
                    .view()
                    .borrow()
                    .pairing
                    .as_ref()
                    .unwrap()
                    .link
                    .clone();
                link.parse::<PairLink>().unwrap().addrs
            };
            assert!(shown().is_empty());
            host.set_lost(false);
            if told {
                engine.core.network_changed();
            } else {
                sleep(ADDRS_RETRY).await;
            }
            sleep(Duration::from_millis(100)).await;
            assert_eq!(
                shown(),
                ["10.0.0.1:1".parse().unwrap()],
                "told of a change: {told}"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn discovery_fills_no_memory() {
        let (_dir, engine, _) = alpha(&MemNet::default()).await;
        let addrs = |n: usize| -> Vec<PathAddr> {
            (0..n)
                .map(|i| format!("10.1.{}.{}:1", i / 200, 1 + i % 200))
                .map(|s| s.parse().unwrap())
                .collect()
        };
        let found = || {
            lock(&engine.core.found)
                .iter()
                .map(|(d, f)| (d.clone(), f.addrs.len()))
                .collect::<HashMap<_, _>>()
        };
        engine.discovered("id-of-beta", addrs(3));
        for i in 0..1000 {
            engine.discovered(&format!("stranger {i}"), addrs(i));
            sleep(Duration::from_millis(1)).await;
        }
        engine.discovered(&"x".repeat(65), addrs(1));
        engine.discovered("", addrs(1));
        engine.discovered("nobody", vec!["127.0.0.1:1".parse().unwrap()]);
        let now = found();
        // The paired one is not among the strangers that make room.
        assert_eq!((now.len(), now["id-of-beta"]), (MAX_FOUND + 1, 3));
        assert!(now.contains_key("stranger 999") && !now.contains_key("stranger 1"));
        assert!(now.values().all(|n| (1..=MAX_FOUND_ADDRS).contains(n)));
        // Gone when it says so, and gone if it says nothing for long.
        engine.discovered("stranger 999", Vec::new());
        assert!(!found().contains_key("stranger 999"));
        sleep(Duration::from_millis(FOUND_FOR_MS)).await;
        engine.discovered("the only one", addrs(1));
        assert_eq!(found().len(), 1);
    }
}
