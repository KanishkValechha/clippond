//! Ties the clipboard, the paired devices and the user interface together.
//!
//! [`Engine`] is the handle that a program holds. [`Core`] is what all the parts
//! share, and each file here adds the methods for one job to it.

mod addresses;
mod clipboard;
mod commands;
mod devices;
mod listen;
mod pairing;
mod saving;
mod sharing;
mod sleep;
#[cfg(test)]
pub(crate) mod tests;
mod timings;
mod view;

pub use timings::Timings;

use crate::{
    api::{Command, Event, Stage, View},
    caller_limits::CallerLimits,
    clip::SyncState,
    clock::{Clock, trace_ns},
    discovery::{self, NearbyDevice, Signals},
    identity::{DeviceId, Identity},
    latch::Latch,
    lock,
    members::{Members, Roster},
    net::{Listener, Net, PathAddr},
    peer::Peer,
    store::{Settings, Store},
    tls::{Tls, Trust},
};
use addresses::{Found, addrs_loop, network_loop};
use clipboard::Jobs;
use clippond_clipboard::{Activity, ClipId, Clipboard};
use listen::accept_loop;
use saving::{DEVICES, LAST_CLIP, SETTINGS, Saver, save_clip_loop, save_loop};
use sleep::{Running, Slept, pulse_loop, sleep_loop};
use std::{
    collections::{BTreeMap, HashMap},
    future::Future,
    io,
    net::SocketAddr,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    runtime::Handle,
    sync::{Notify, broadcast, mpsc, watch},
    task::AbortHandle,
    time::timeout,
};
use view::{Ui, view_loop};

/// Where mDNS runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mdns {
    Off,
    On,
    LoopbackOnly,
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
        let core = Arc::new(Core::new(config)?);
        let listener = core.bind().await.ok();
        core.now_listening(listener.as_deref().map(Listener::port));
        core.spawn(accept_loop(core.clone(), listener));
        core.start_clipboard()?;
        let ids: Vec<_> = core.members.read().active().map(|(id, _)| id).collect();
        for id in ids {
            core.start_peer(id);
        }
        core.publish();
        core.start_loops();
        let (commands, mut inbox) = mpsc::unbounded_channel();
        let c = core.clone();
        core.spawn(async move {
            while let Some(command) = inbox.recv().await {
                c.run_command(command).await;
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
        let connections = self.core.fall_asleep();
        let heard = async {
            for c in connections {
                c.ended.wait().await;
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

    /// Whether a clip is on its way, to a connected device or from one, or between
    /// us and the clipboard. Stopping now would break that off.
    pub fn is_busy(&self) -> bool {
        let peers = self.core.all_peers();
        peers.iter().any(|p| p.is_busy(self.core.timings.stall))
            || !lock(&self.core.jobs.todo).is_empty()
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

/// Lock order: a peer's own state comes before anything here. Most locks here are
/// held alone. Those held while taking another are `ui` before an `Offer`, `peers`
/// before `members`, and three that put whole jobs in order and so come before all
/// they need: `activity`, and `writing` and `writing_clip` in the [`Saver`].
pub(crate) struct Core {
    // Who we are, and what the program chose.
    pub me: DeviceId,
    /// Of this run of the program.
    session: u64,
    platform: String,
    pub timings: Timings,
    pub tls: Tls,
    pub clock: Arc<dyn Clock>,
    runtime: Handle,

    // What survives a restart.
    saver: Saver,
    settings: Mutex<Settings>,
    members: Roster,

    // The clipboard, and the clip that all devices share.
    clipboard: Arc<dyn Clipboard>,
    inline_clipboard: Option<Duration>,
    jobs: Jobs,
    activity: Mutex<Option<Activity>>,
    pub sync: Mutex<SyncState>,

    // The network, and where devices are.
    pub net: Arc<dyn Net>,
    listen: SocketAddr,
    advertise: Option<Vec<PathAddr>>,
    extra_peers: Vec<PathAddr>,
    port: Mutex<Option<u16>>,
    addrs: Mutex<Vec<PathAddr>>,
    /// The system could not list them.
    addrs_unknown: Notify,
    mdns: Mdns,
    pub discovery: Signals,
    /// Addresses from discovery, by discovery ID.
    found: Mutex<HashMap<String, Found>>,
    /// Devices showing a pairing window, by discovery ID.
    nearby: Mutex<Vec<NearbyDevice>>,
    network_refused: AtomicBool,

    // The other devices.
    peers: Mutex<BTreeMap<DeviceId, Arc<Peer>>>,
    pub callers: CallerLimits,
    /// For connections and attempts to make them.
    numbers: AtomicU64,

    // Whether we take part.
    paused: AtomicBool,
    /// The computer is going to sleep or the app is quitting. Nothing is
    /// dialled or accepted.
    asleep: AtomicBool,
    running: Mutex<Running>,
    slept: Mutex<Slept>,
    on_battery: AtomicBool,

    // What the user sees.
    ui: Mutex<Ui>,
    /// The view is out of date.
    pub dirty: Notify,
    view: watch::Sender<Arc<View>>,
    events: broadcast::Sender<Event>,

    // The end, in this order.
    stopping: Latch,
    stopped: Latch,
    /// Ends every task.
    pub stop: Arc<Latch>,
}

impl Core {
    /// Loads the profile. Nothing runs yet.
    fn new(config: Config) -> io::Result<Self> {
        let store = Store::open(&config.dir)?;
        let identity = Identity::load_or_create(&store.key_path())?;
        let members: Members = store.load(DEVICES, Members::default)?;
        let settings: Settings = store.load(SETTINGS, Settings::after_damage)?;
        let mut sync = SyncState::new(identity.id);
        sync.unwatched = !config.clipboard.sees_copies();
        // Without it we only know less about what is on the clipboard. Whatever
        // the others hold may then replace it, so an error need not stop us.
        sync.recall(store.load(LAST_CLIP, || None).unwrap_or_default());
        let trust = Arc::new(Trust::default());
        let members = Roster::new(members, trust.clone());
        let mut session = [0; 8];
        getrandom::fill(&mut session).expect("the system has randomness");
        let access = config.clipboard.access();
        let boot_ms = config.clock.boot_ms();
        sync.look_again(boot_ms);
        Ok(Self {
            me: identity.id,
            session: u64::from_le_bytes(session),
            platform: config.platform,
            timings: config.timings,
            tls: Tls::new(&identity, trust),
            clock: config.clock,
            runtime: Handle::current(),

            saver: Saver::new(store),
            paused: AtomicBool::new(settings.paused),
            view: watch::Sender::new(Arc::new(View {
                me: identity.id,
                name: String::new(),
                paused: settings.paused,
                clipboard: access.clone(),
                port: None,
                network_refused: false,
                devices: Vec::new(),
                last: None,
                pairing: None,
                attempt: None,
                nearby: Vec::new(),
                notices: Vec::new(),
            })),
            settings: Mutex::new(settings),
            members,

            clipboard: config.clipboard,
            inline_clipboard: config.inline_clipboard,
            jobs: Jobs::default(),
            activity: Mutex::new(None),
            sync: Mutex::new(sync),

            net: config.net,
            listen: config.listen,
            advertise: config.advertise,
            extra_peers: config.extra_peers,
            port: Mutex::new(None),
            addrs: Mutex::default(),
            addrs_unknown: Notify::new(),
            mdns: config.mdns,
            discovery: Signals::new(),
            found: Mutex::default(),
            nearby: Mutex::default(),
            network_refused: AtomicBool::new(false),

            peers: Mutex::default(),
            callers: CallerLimits::default(),
            numbers: AtomicU64::new(1),

            asleep: AtomicBool::new(false),
            running: Mutex::new(Running {
                at: boot_ms,
                suspensions: 0,
            }),
            slept: Mutex::default(),
            on_battery: AtomicBool::new(false),

            ui: Mutex::new(Ui {
                name: config.name,
                access,
                notices: Vec::new(),
                next_notice: 1,
                pairing: None,
                attempt: None,
                joining: None,
                last: None,
            }),
            dirty: Notify::new(),
            events: broadcast::Sender::new(1024),

            stopping: Latch::new(),
            stopped: Latch::new(),
            stop: Arc::new(Latch::new()),
        })
    }

    /// Begins to hear of copies.
    fn start_clipboard(self: &Arc<Self>) -> io::Result<()> {
        if self.inline_clipboard.is_none() {
            let me = self.clone();
            std::thread::Builder::new()
                .name("clipboard".into())
                .spawn(move || me.clipboard_thread())?;
        }
        let weak = Arc::downgrade(self);
        self.clipboard.subscribe(Box::new(move |e| {
            if let Some(core) = weak.upgrade() {
                core.clipboard_event(e);
            }
        }));
        Ok(())
    }

    fn start_loops(self: &Arc<Self>) {
        self.spawn(view_loop(self.clone()));
        self.spawn(sleep_loop(self.clone()));
        self.spawn(pulse_loop(self.clone()));
        self.spawn(network_loop(self.clone()));
        self.spawn(addrs_loop(self.clone()));
        self.spawn(save_loop(self.clone()));
        self.spawn(save_clip_loop(self.clone()));
        if self.mdns != Mdns::Off {
            self.spawn(discovery::run(self.clone(), self.mdns, discovery::PORT));
        }
    }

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
        self.asleep.load(Relaxed)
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

    fn all_peers(&self) -> Vec<Arc<Peer>> {
        lock(&self.peers).values().cloned().collect()
    }
}
