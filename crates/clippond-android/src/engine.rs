//! The running engine, for Kotlin.

use crate::{
    clipboard::{Copied, PhoneClipboard, Sent, SystemClipboard},
    net::AndroidNet,
    view::View,
};
use clippond_clipboard::ClipId;
use clippond_core::{
    api::{
        self, Command, Delivery, DeviceState, Event, NotSent, NoticeKind, RefusedBecause, Stage,
    },
    clock::SystemClock,
    engine::{Config, Engine, Mdns, Timings},
    identity::DeviceId,
    net::{self, PathAddr},
    store::{Settings, Store},
};
use std::{fs, io, net::Ipv6Addr, path::Path, sync::Arc, time::Duration};
use tokio::{
    runtime::Runtime,
    sync::broadcast::{self, error::RecvError},
    time::timeout,
};

const PORT: u16 = 48653;
/// How long a tap on "Send" waits before it says that the clip is on its way.
const ANSWER: Duration = Duration::from_millis(2500);

#[derive(uniffi::Record)]
pub struct Setup {
    /// Holds the device's key, so it must not be in a backup.
    pub folder: String,
    /// Where images from other devices are kept for pasting.
    pub images: String,
    /// The phone's own name. The user may have chosen another.
    pub device_name: String,
    /// The clip of ours that is still on the clipboard, if any.
    pub marker: Option<ClipId>,
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum StartError {
    #[error("this phone's key is damaged")]
    DamagedKey,
    #[error("{why}")]
    Other { why: String },
}

impl From<io::Error> for StartError {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::InvalidData => Self::DamagedKey,
            _ => Self::Other { why: e.to_string() },
        }
    }
}

/// Called on the engine's threads. Must not block or throw.
#[uniffi::export(with_foreign)]
pub trait Observer: Send + Sync {
    fn view_changed(&self, view: View);
    /// A clip is on the clipboard for certain, there or here.
    fn arrived(&self, device: DeviceId, way: Way);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, uniffi::Enum)]
pub enum Way {
    There,
    Here,
}

/// What became of something the user sent by hand.
#[derive(Clone, PartialEq, Eq, Debug, uniffi::Enum)]
pub enum SendOutcome {
    /// It is on the clipboard of the device with this name.
    Sent {
        to: String,
    },
    /// It is still on its way to a device that is connected.
    Sending {
        to: String,
    },
    /// Nobody has it yet. It goes to whoever connects within five minutes.
    Waiting,
    Refused {
        by: String,
        reason: RefusedBecause,
    },
    NotSent {
        why: NotSent,
    },
    /// Marked as private.
    Sensitive,
    /// It came from another device in the first place.
    AlreadyThere,
    NoDevices,
    Paused,
    Failed,
}

#[derive(uniffi::Object)]
pub struct Clippond {
    runtime: Option<Runtime>,
    engine: Engine,
    clipboard: Arc<PhoneClipboard>,
}

impl Drop for Clippond {
    fn drop(&mut self) {
        // Kotlin may let go on a thread that must not wait.
        if let Some(r) = self.runtime.take() {
            r.shutdown_background();
        }
    }
}

#[uniffi::export]
impl Clippond {
    /// Blocks while it reads its files.
    #[uniffi::constructor]
    pub fn start(
        setup: Setup,
        clipboard: Arc<dyn SystemClipboard>,
        observer: Arc<dyn Observer>,
    ) -> Result<Arc<Self>, StartError> {
        net::allow_many_connections();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("clippond")
            .enable_all()
            .build()?;
        let folder = Path::new(&setup.folder);
        let chosen: Settings =
            Store::open(folder)?.load("settings.json", Settings::after_damage)?;
        let clipboard = Arc::new(PhoneClipboard::new(
            clipboard,
            setup.images.into(),
            setup.marker,
        ));
        let engine = runtime.block_on(Engine::start(Config {
            dir: folder.to_path_buf(),
            // Android's host name is always "localhost".
            name: chosen.name.is_none().then_some(setup.device_name),
            platform: "Android".into(),
            listen: (Ipv6Addr::UNSPECIFIED, PORT).into(),
            advertise: None,
            extra_peers: Vec::new(),
            mdns: Mdns::Off,
            timings: Timings {
                // The processor stops and goes on all the time with the screen off.
                sleep_limit: None,
                ..Timings::default()
            },
            clipboard: clipboard.clone(),
            net: Arc::new(AndroidNet::default()),
            clock: Arc::new(SystemClock { skew_ms: 0 }),
            inline_clipboard: None,
        }))?;
        runtime.spawn(tell_views(engine.clone(), observer.clone()));
        runtime.spawn(tell_arrivals(engine.events(), observer));
        Ok(Arc::new(Self {
            runtime: Some(runtime),
            engine,
            clipboard,
        }))
    }

    /// Sends what the user asked to send, and waits a moment for an answer.
    pub async fn send(&self, clip: Copied) -> SendOutcome {
        let (engine, clipboard) = (self.engine.clone(), self.clipboard.clone());
        let done = self
            .handle()
            .spawn(async move { send(&engine, &clipboard, clip).await });
        done.await.unwrap_or(SendOutcome::Failed)
    }

    /// Hands over what was just copied on this phone, and waits for no answer. It
    /// reads the image, so don't call it on the main thread.
    pub fn copied(&self, clip: Copied) {
        copied(&self.engine, &self.clipboard, clip);
    }

    /// Whether a clip is on its way, so that ending the app would break it off.
    pub fn is_busy(&self) -> bool {
        self.engine.is_busy()
    }

    pub fn pair_with_link(&self, link: String) {
        self.engine.send(Command::PairWithLink { link });
    }
    /// `address` is what the other screen shows, such as `192.168.1.4:48653`.
    pub fn pair_with_code(&self, address: String, code: String) {
        let target = match address.contains(':') {
            true => address,
            false => format!("{address}:{PORT}"),
        };
        self.engine.send(Command::PairWithCode { target, code });
    }
    pub fn cancel_pairing(&self) {
        self.engine.send(Command::CancelPairing);
    }
    pub fn remove_device(&self, device: DeviceId, and_introduced: bool) {
        self.engine.send(Command::RemoveDevice {
            device,
            and_introduced,
        });
    }
    pub fn get_last_clip(&self, device: DeviceId) {
        self.engine.send(Command::GetLastClip { device });
    }
    pub fn set_paused(&self, paused: bool) {
        self.engine.send(Command::SetPaused { paused });
    }
    pub fn set_name(&self, name: String) {
        self.engine.send(Command::SetName { name: Some(name) });
    }
    pub fn dismiss_notice(&self, id: u64) {
        self.engine.send(Command::DismissNotice { id });
    }
    /// The user is looking, so check every device now.
    pub fn probe(&self) {
        self.engine.send(Command::Probe);
    }
    pub fn network_changed(&self) {
        self.engine.send(Command::NetworkChanged);
    }
    pub fn save_battery(&self, save: bool) {
        self.engine.send(Command::OnBattery { on_battery: save });
    }
    /// Where the system found a device on this network, each as `ip:port`.
    pub fn discovered(&self, discovery_id: String, addresses: Vec<String>) {
        let addrs = addresses.iter().filter_map(|a| a.parse().ok());
        self.engine
            .discovered(&discovery_id, addrs.map(PathAddr::lan).collect());
    }

    /// Tells the others that the phone is asleep. Returns when they have heard
    /// it, or after a second.
    pub async fn go_to_sleep(&self) {
        let engine = self.engine.clone();
        let done = self
            .handle()
            .spawn(async move { engine.go_to_sleep().await });
        let _ = done.await;
    }
    pub fn woke_up(&self) {
        self.engine.send(Command::DidWake);
    }
}

impl Clippond {
    fn handle(&self) -> &tokio::runtime::Handle {
        self.runtime.as_ref().expect("taken only on drop").handle()
    }
}

async fn tell_views(engine: Engine, observer: Arc<dyn Observer>) {
    let mut views = engine.view();
    loop {
        let view = View::from(&**views.borrow_and_update());
        observer.view_changed(view);
        if views.changed().await.is_err() {
            return;
        }
    }
}

async fn tell_arrivals(mut events: broadcast::Receiver<Event>, observer: Arc<dyn Observer>) {
    loop {
        let (stage, peer) = match events.recv().await {
            Ok(Event::Trace {
                stage,
                peer: Some(peer),
                ..
            }) => (stage, peer),
            Err(RecvError::Closed) => return,
            // Missing some does no harm. There will be more.
            _ => continue,
        };
        match stage {
            Stage::Confirmed => observer.arrived(peer, Way::There),
            Stage::Written => observer.arrived(peer, Way::Here),
            _ => {}
        }
    }
}

pub(crate) fn copied(engine: &Engine, clipboard: &PhoneClipboard, clip: Copied) {
    let nobody_gets_it = {
        let view = engine.view();
        let v = view.borrow();
        v.paused || v.devices.is_empty()
    };
    // With a marker, it came from another device.
    if nobody_gets_it || clip.sensitive || clip.marker.is_some() {
        if let Some(path) = &clip.image {
            let _ = fs::remove_file(path);
        }
        return;
    }
    // Only an image can fail, if its file is gone. Then there is nothing to send.
    let _ = clipboard.send(clip, Sent::ByItself);
}

pub(crate) async fn send(engine: &Engine, clipboard: &PhoneClipboard, clip: Copied) -> SendOutcome {
    let before = engine.view().borrow().clone();
    if before.devices.is_empty() {
        return SendOutcome::NoDevices;
    }
    if before.paused {
        return SendOutcome::Paused;
    }
    let sensitive = clip.sensitive;
    let mut events = engine.events();
    match clipboard.send(clip, Sent::ByHand) {
        Err(_) => return SendOutcome::Failed,
        Ok(false) => return SendOutcome::AlreadyThere,
        Ok(true) if sensitive => return SendOutcome::Sensitive,
        Ok(true) => {}
    }
    let last_notice = before.notices.iter().map(|n| n.id).max().unwrap_or(0);
    let mut ours = None;
    let answer = timeout(
        ANSWER,
        until_settled(engine, &mut events, last_notice, &mut ours),
    );
    match answer.await {
        Ok(outcome) => outcome,
        Err(_) => unsettled(&engine.view().borrow(), ours),
    }
}

/// Nobody has said that they have it, and it is not clear that nobody will.
fn unsettled(v: &api::View, ours: Option<ClipId>) -> SendOutcome {
    let Some(last) = v.last.as_ref().filter(|l| Some(l.id) == ours) else {
        // The engine could make nothing of it, or something else came after it.
        return SendOutcome::Failed;
    };
    let under_way = |d: &&api::Device| {
        let refused =
            |(id, x): &(DeviceId, Delivery)| *id == d.id && matches!(x, Delivery::Refused { .. });
        is_there(d) && !d.paused && !last.deliveries.iter().any(refused)
    };
    match v.devices.iter().find(under_way) {
        Some(d) => SendOutcome::Sending { to: d.name.clone() },
        None => SendOutcome::Waiting,
    }
}

/// Resolves once somebody has the clip, or it is clear that nobody will.
async fn until_settled(
    engine: &Engine,
    events: &mut broadcast::Receiver<Event>,
    last_notice: u64,
    ours: &mut Option<ClipId>,
) -> SendOutcome {
    let mut views = engine.view();
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Ok(Event::Trace { clip, stage: Stage::Read, peer: None, .. }) => *ours = Some(clip),
                Ok(Event::Trace { clip, stage: Stage::Confirmed, peer: Some(peer), .. })
                    if *ours == Some(clip) =>
                {
                    let to = name_of(&views.borrow(), &peer);
                    return SendOutcome::Sent { to };
                }
                Err(RecvError::Closed) => return SendOutcome::Failed,
                _ => {}
            },
            changed = views.changed() => if changed.is_err() {
                return SendOutcome::Failed;
            },
        }
        if let Some(settled) = settled(&views.borrow(), *ours, last_notice) {
            return settled;
        }
    }
}

/// What the view says about the clip, if that is final.
fn settled(v: &api::View, ours: Option<ClipId>, last_notice: u64) -> Option<SendOutcome> {
    let not_sent = v.notices.iter().find_map(|n| match n.kind {
        NoticeKind::NotSent { why } if n.id > last_notice => Some(why),
        _ => None,
    });
    if let Some(why) = not_sent {
        return Some(SendOutcome::NotSent { why });
    }
    let last = v.last.as_ref().filter(|l| Some(l.id) == ours)?;
    let there = |id: &DeviceId| v.devices.iter().any(|d| d.id == *id && is_there(d));
    let mut refused = None;
    for (id, delivery) in last.deliveries.iter().filter(|(id, _)| there(id)) {
        match delivery {
            Delivery::Refused { reason } => refused = Some((id, *reason)),
            _ => return None,
        }
    }
    Some(match refused {
        Some((id, reason)) => SendOutcome::Refused {
            by: name_of(v, id),
            reason,
        },
        // A device that is just coming back may still take it in time.
        None if reconnecting(v) => return None,
        None => SendOutcome::Waiting,
    })
}

fn is_there(d: &api::Device) -> bool {
    matches!(d.state, DeviceState::Connected | DeviceState::Checking)
}

fn reconnecting(v: &api::View) -> bool {
    v.devices
        .iter()
        .any(|d| d.state == DeviceState::Reconnecting)
}

fn name_of(v: &api::View, id: &DeviceId) -> String {
    let device = v.devices.iter().find(|d| d.id == *id);
    device.map(|d| d.name.clone()).unwrap_or_default()
}
