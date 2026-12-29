//! The whole app on a desktop that nobody can see, with what a desktop has beside
//! the windows: a bar that shows icons, and a service that announces sleep. The
//! tests run themselves again inside `scripts/private-desktop.sh`.
//!
//! Whether the popup is open can be told twice. With no device paired it shows a code
//! to pair with, which the app offers only for so long. And its place on the screen
//! is white, which `grim` reads.

#![cfg(target_os = "linux")]

use clippond_clipboard::conformance::run_in_private_desktop;
use clippond_core::{api::View, control::Client};
use std::{
    collections::HashMap,
    io::Read,
    os::unix::net::UnixStream,
    process::{Child, Command, Output, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use zbus::{
    Connection, OwnedFd, OwnedVariant, Proxy, Variant, block_on, connection, fdo, interface,
    message::Header, object_server::SignalEmitter,
};

const PATIENCE: Duration = Duration::from_secs(10);
/// Long enough for anything that shouldn't happen.
const NOTHING_COMES: Duration = Duration::from_millis(500);

/// None if the tests have run elsewhere, and passed. There is one screen and one
/// bus, so they take turns.
fn desktop() -> Option<MutexGuard<'static, ()>> {
    static ELSEWHERE: OnceLock<Option<i32>> = OnceLock::new();
    static TURN: Mutex<()> = Mutex::new(());
    let run = || run_in_private_desktop().map(|s| s.code().unwrap_or(-1));
    match ELSEWHERE.get_or_init(run) {
        None => Some(TURN.lock().unwrap_or_else(|e| e.into_inner())),
        // 2 if this computer can't, and the script has said why.
        Some(0 | 2) => None,
        Some(other) => panic!("failed in the private desktop, see above ({other})"),
    }
}

struct App {
    process: Child,
    dir: tempfile::TempDir,
}

impl App {
    fn start(options: &[&str]) -> Self {
        let dir = tempfile::Builder::new().prefix("cs").tempdir_in("/tmp");
        let dir = dir.unwrap();
        let process = command(&dir, options).spawn().unwrap();
        let app = Self { process, dir };
        until("it answers", || app.view());
        app
    }
    /// What happens when somebody starts it a second time.
    fn start_again(&self, options: &[&str]) -> Output {
        command(&self.dir, options).output().unwrap()
    }
    fn view(&self) -> Option<View> {
        Client::connect(self.dir.path()).ok()??.view().ok()
    }
    fn offers(&self) -> bool {
        self.view().unwrap().pairing.is_some()
    }
    fn is_open(&self) -> bool {
        let (offers, seen) = (self.offers(), popup_is_seen());
        assert_eq!(
            offers, seen,
            "on the left what it offers, on the right the screen"
        );
        seen
    }
    fn opens(&self) {
        let open = || (self.offers() && popup_is_seen()).then_some(());
        until("the popup opens", open);
    }
    fn closes(&self) {
        let closed = || (!self.offers() && !popup_is_seen()).then_some(());
        until("the popup closes", closed);
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// One pixel in the upper left of where the popup goes. The desktop is black.
fn popup_is_seen() -> bool {
    popup_pixel() == [255; 3]
}

fn popup_pixel() -> [u8; 3] {
    let grim = Command::new("grim")
        .args(["-g", "1604,24 1x1", "-t", "ppm", "-"])
        .output()
        .expect("this test needs grim");
    *grim.stdout.last_chunk().unwrap()
}

/// Something that only the desktop itself can do.
fn sway(command: &str) {
    let done = Command::new("swaymsg").args(["-q", command]).status();
    assert!(done.unwrap().success(), "{command}");
}

fn command(dir: &tempfile::TempDir, options: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_clippond-desktop"));
    command
        .args(["--fake-clipboard", "--no-mdns", "--bind", "127.0.0.1"])
        .args(["--port", "0", "--name", "Lab", "--profile"])
        .arg(dir.path())
        .args(options)
        // The private desktop has a bus for the user, and none for the system.
        .env(
            "DBUS_SYSTEM_BUS_ADDRESS",
            std::env::var_os("DBUS_SESSION_BUS_ADDRESS").unwrap(),
        )
        .stdin(Stdio::null());
    command
}

fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(start.elapsed() < PATIENCE, "waited in vain until {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A bar, as far as an icon is concerned.
struct Bar {
    items: mpsc::Sender<(String, String)>,
}

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl Bar {
    /// Some give a name on the bus, and others the path of an object.
    fn register_status_notifier_item(&self, item: String, #[zbus(header)] from: Header<'_>) {
        let sender = from.sender().unwrap().to_string();
        let found = match item.starts_with('/') {
            true => (sender, item),
            false => (item, "/StatusNotifierItem".into()),
        };
        self.items.send(found).unwrap();
    }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }
}

type Layout = (i32, HashMap<String, OwnedVariant>, Vec<OwnedVariant>);

/// The icon, as the bar gets to know it.
struct Icon {
    item: Proxy<'static>,
    menu: Proxy<'static>,
}

impl Icon {
    fn new(bus: &Connection, (name, path): (String, String)) -> Self {
        let proxy = |path: String, interface: &'static str| {
            block_on(Proxy::new(bus, name.clone(), path, interface)).unwrap()
        };
        Self {
            item: proxy(path, "org.kde.StatusNotifierItem"),
            menu: proxy("/MenuBar".into(), "com.canonical.dbusmenu"),
        }
    }
    fn click(&self) {
        block_on(self.item.call_method("Activate", &(0, 0))).unwrap();
    }
    /// Its title, as Omarchy's bar shows nothing else of it.
    fn tooltip(&self) -> String {
        type Pictures = Vec<(i32, i32, Vec<u8>)>;
        let all = block_on(self.item.get_property("ToolTip"));
        let (_, _, title, _): (String, Pictures, String, String) = all.unwrap();
        title
    }
    fn entries(&self) -> Vec<(i32, String)> {
        let nothing: &[&str] = &[];
        let all_of_it = (0, -1, nothing);
        let menu = self.menu.call("GetLayout", &all_of_it);
        let (_, (_, _, entries)): (u32, Layout) = block_on(menu).unwrap();
        let entries = entries.into_iter().map(|e| Layout::try_from(e).unwrap());
        entries
            .filter_map(|(id, about, _)| {
                let label = about.get("label")?.try_clone().ok()?;
                Some((id, String::try_from(label).ok()?))
            })
            .collect()
    }
    fn choose(&self, label: &str) {
        let entry = until(label, || self.entries().into_iter().find(|e| e.1 == label));
        let event = (entry.0, "clicked", Variant::from(0), 0u32);
        // No answer comes if that was "Quit". What it did is looked at elsewhere.
        let _ = block_on(self.menu.call_method("Event", &event));
    }
}

#[test]
fn the_icon_and_its_menu() {
    let Some(_turn) = desktop() else { return };
    let mut app = App::start(&["--at-login"]);
    std::thread::sleep(NOTHING_COMES);
    assert!(!app.is_open(), "nobody has asked for it");
    // The bar may well start after the app.
    let (items, offered) = mpsc::channel();
    let bus = connection::Builder::session()
        .serve_at("/StatusNotifierWatcher", Bar { items })
        .name("org.kde.StatusNotifierWatcher")
        .build();
    let bus = block_on(bus).unwrap();
    let icon = Icon::new(&bus, offered.recv_timeout(PATIENCE).unwrap());
    icon.click();
    app.opens();
    // Longer than between the two clicks of a double click.
    std::thread::sleep(NOTHING_COMES);
    icon.click();
    app.closes();
    let labels: Vec<_> = icon.entries().into_iter().map(|e| e.1).collect();
    assert_eq!(
        labels,
        ["Pair a Device…", "Pause", "Settings…", "Quit Clippond"]
    );
    icon.choose("Pause");
    until("it pauses", || app.view()?.paused.then_some(()));
    until("the tooltip says so", || {
        icon.tooltip().contains("aused").then_some(())
    });
    icon.choose("Resume");
    until("it goes on", || (!app.view()?.paused).then_some(()));
    icon.choose("Pair a Device…");
    app.opens();
    icon.choose("Quit Clippond");
    let status = until("it ends", || app.process.try_wait().unwrap());
    assert!(status.success());
}

#[test]
fn opening_it_again_brings_up_the_popup() {
    let Some(_turn) = desktop() else { return };
    // Without a bar this is the only way in.
    let app = App::start(&["--at-login"]);
    // A desktop may go through its autostart folder twice.
    assert!(app.start_again(&["--at-login"]).status.success());
    // The app has only just started, and its first popup takes longer.
    std::thread::sleep(3 * NOTHING_COMES);
    assert!(!app.is_open(), "nobody has asked for it");
    assert!(app.start_again(&[]).status.success());
    app.opens();
    // Whoever does it once more wants to see it, and not to have it go away.
    assert!(app.start_again(&[]).status.success());
    std::thread::sleep(NOTHING_COMES);
    assert!(app.is_open());
    // Links come this way as well.
    assert!(app.start_again(&["clippond://nonsense"]).status.success());
    assert!(app.view().is_some());
}

#[test]
fn a_screen_comes_and_goes() {
    let Some(_turn) = desktop() else { return };
    // Hyprland has a screen of its own, which sway can't take away.
    if std::env::var("XDG_CURRENT_DESKTOP").as_deref() == Ok("Hyprland") {
        return;
    }
    let app = App::start(&["--open"]);
    app.opens();
    sway("output HEADLESS-1 unplug");
    until("it closes with its screen", || {
        (!app.offers()).then_some(())
    });
    // There is nowhere to show it, and that doesn't last.
    app.start_again(&[]);
    std::thread::sleep(NOTHING_COMES);
    sway("create_output");
    sway("output * resolution 1920x1080 position 0 0 scale 1");
    std::thread::sleep(NOTHING_COMES);
    if !app.offers() {
        app.start_again(&[]);
    }
    app.opens();
}

#[test]
fn says_why_it_cannot_start() {
    let Some(_turn) = desktop() else { return };
    let dir = tempfile::tempdir().unwrap();
    let out = command(&dir, &[]).env("WAYLAND_DISPLAY", "gone").output();
    let out = out.unwrap();
    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("needs a Wayland desktop"), "{said}");
}

type Groups = HashMap<String, HashMap<String, OwnedVariant>>;

/// The part of the desktop's portal that tells how it looks.
struct Portal {
    works: Arc<AtomicBool>,
}

#[interface(name = "org.freedesktop.portal.Settings")]
impl Portal {
    fn read_all(&self, _groups: Vec<String>) -> fdo::Result<Groups> {
        if !self.works.load(Ordering::Relaxed) {
            return Err(fdo::Error::Failed("still starting".into()));
        }
        let dark = OwnedVariant::from(1u32);
        let appearance = HashMap::from([("color-scheme".into(), dark)]);
        Ok(HashMap::from([(APPEARANCE.into(), appearance)]))
    }
    #[zbus(signal)]
    async fn setting_changed(
        emitter: &SignalEmitter<'_>,
        group: &str,
        key: &str,
        value: Variant<'_>,
    ) -> zbus::Result<()>;
}

const APPEARANCE: &str = "org.freedesktop.appearance";

#[test]
fn follows_a_portal_that_failed_at_first() {
    let Some(_turn) = desktop() else { return };
    const PATH: &str = "/org/freedesktop/portal/desktop";
    let works = Arc::new(AtomicBool::new(false));
    let portal = Portal {
        works: works.clone(),
    };
    let bus = connection::Builder::session()
        .serve_at(PATH, portal)
        .name("org.freedesktop.portal.Desktop")
        .build();
    let bus = block_on(bus).unwrap();
    let app = App::start(&["--open"]);
    app.opens();
    works.store(true, Ordering::Relaxed);
    // Of something else, as GPUI hears of light and dark by itself.
    let portal = SignalEmitter::new(&bus, PATH).unwrap();
    let changed = Portal::setting_changed(&portal, APPEARANCE, "contrast", Variant::from(0u32));
    block_on(changed).unwrap();
    until("the popup is dark", || {
        (app.offers() && popup_pixel() != [255; 3]).then_some(())
    });
}

/// The service that announces sleep. Whoever holds the other end of the last pipe
/// keeps the computer awake.
struct Login {
    held: mpsc::Sender<UnixStream>,
}

#[interface(name = "org.freedesktop.login1.Manager")]
impl Login {
    fn inhibit(&self, what: &str, _who: &str, _why: &str, mode: &str) -> OwnedFd {
        assert_eq!((what, mode), ("sleep", "delay"));
        let (ours, theirs) = UnixStream::pair().unwrap();
        self.held.send(ours).unwrap();
        std::os::fd::OwnedFd::from(theirs).into()
    }
    #[zbus(signal)]
    async fn prepare_for_sleep(emitter: &SignalEmitter<'_>, sleeps: bool) -> zbus::Result<()>;
}

#[test]
fn holds_up_sleep_only_until_the_others_know() {
    let Some(_turn) = desktop() else { return };
    let (held, holds) = mpsc::channel();
    const PATH: &str = "/org/freedesktop/login1";
    let bus = connection::Builder::session()
        .serve_at(PATH, Login { held })
        .name("org.freedesktop.login1")
        .build();
    let bus = block_on(bus).unwrap();
    let _app = App::start(&["--at-login"]);
    let logind = SignalEmitter::new(&bus, PATH).unwrap();
    for _ in 0..2 {
        let mut hold = holds.recv_timeout(PATIENCE).unwrap();
        hold.set_read_timeout(Some(NOTHING_COMES)).unwrap();
        assert!(hold.read(&mut [0]).is_err(), "it lets go too early");
        block_on(Login::prepare_for_sleep(&logind, true)).unwrap();
        // Systems wait for 5 seconds at most.
        hold.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
        assert_eq!(hold.read(&mut [0]).unwrap(), 0, "it never lets go");
        block_on(Login::prepare_for_sleep(&logind, false)).unwrap();
    }
}

/// Whoever put it in place then brings back the version before.
#[test]
fn a_new_version_that_cannot_start_makes_room() {
    let Some(_turn) = desktop() else { return };
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("device.key"), "damaged").unwrap();
    let installing = |version: &str| {
        let trial = format!(r#"{{"installing": "{version}"}}"#);
        std::fs::write(dir.path().join("updates.json"), trial).unwrap();
    };
    // One that never came, so this is the version from before.
    installing("99.0.0");
    let mut app = command(&dir, &["--at-login"]).spawn().unwrap();
    std::thread::sleep(3 * NOTHING_COMES);
    let ended = app.try_wait().unwrap();
    app.kill().unwrap();
    app.wait().unwrap();
    assert!(ended.is_none(), "it stays and says why");

    installing(env!("CARGO_PKG_VERSION"));
    let mut app = command(&dir, &["--at-login"]).spawn().unwrap();
    until("it ends", || app.try_wait().unwrap());
}
