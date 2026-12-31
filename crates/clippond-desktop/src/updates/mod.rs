//! Looks for a newer version, and has it put in place at a moment when that
//! disturbs nothing.
//!
//! [`Updater`] lives on the main thread. What takes long runs on a thread of its
//! own and sends back [`Step`]s. What to believe and when to look is decided in
//! `clippond-update`, and what only one system can do is behind [`Outside`].

mod fetch;
mod moment;
#[cfg(test)]
pub mod tests;

pub use moment::{Moment, holds_a_clip};

use crate::popup::Clock;
use clippond_update::{Found, Invalid, LIMIT, News, Offer, State, Updates, Version, page};
use gpui::{App, AsyncApp, Context, EventEmitter, WeakEntity};
use std::{
    fs::{self, DirBuilder, File},
    io::{self, Write},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

/// How often we see whether something is due. Timers stop while the computer
/// sleeps, so a long one would be late.
const TICK: Duration = Duration::from_secs(60);
/// Somebody is waiting for it.
const SOON: Duration = Duration::from_millis(250);
/// No clip takes so long. A device that keeps announcing new ones could otherwise put
/// off every update.
const LONGEST: Duration = Duration::from_secs(10 * 60);
/// A version that has run for so long will go on running.
const TRIAL: Duration = Duration::from_secs(5);

/// Why it didn't work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The server can't be reached.
    Offline,
    /// It has no answer, or none that is of use.
    Server,
    /// What came isn't what we signed.
    NotOurs,
    /// It couldn't be written, most likely because the disk is full.
    Disk,
    /// The system doesn't let us replace the app.
    Refused,
    /// The new version doesn't run here.
    Broken,
}

/// What the updater needs from the world. Calls may take long, except those that
/// begin with a question.
pub trait Outside: Send + Sync {
    /// Writes what is at this address, and no more than `limit` bytes of it. Says
    /// now and then how much there is.
    fn fetch(
        &self,
        url: &str,
        limit: u64,
        into: &mut dyn Write,
        so_far: &dyn Fn(u64),
    ) -> Result<(), Trouble> {
        fetch::fetch(url, limit, into, so_far)
    }
    /// Whether the app may replace itself where it is, by way of this folder.
    fn can_install(&self, folder: &Path) -> bool;
    /// Whether the system's own updates bring new versions.
    fn comes_with_system(&self) -> bool;
    /// Whether another version has taken the place of this one while it ran.
    fn was_replaced(&self) -> bool;
    /// Makes a checked download ready in this folder, so that only the last step is
    /// left.
    fn prepare(&self, file: &Path, version: Version, folder: &Path) -> Result<(), Trouble>;
    /// Has the new version start once this one has ended.
    fn hand_over(&self, folder: &Path) -> Result<(), Trouble>;
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Doing {
    #[default]
    Nothing,
    Looking,
    /// Only if the user asked for it.
    Looked(Result<Found, Trouble>),
    /// In percent.
    Fetching(u8),
    /// All is there, and it waits for a good moment.
    Ready,
    Failed(Trouble),
}

impl Doing {
    /// Something is under way, so nothing else may begin.
    pub fn is_work(self) -> bool {
        matches!(self, Self::Looking | Self::Fetching(_) | Self::Ready)
    }
}

/// The new version takes over as soon as this process has ended.
pub struct Leave;

enum Step {
    Percent(u8),
    Done(Result<(), Trouble>),
}

pub struct Updater {
    kept: Updates,
    outside: Arc<dyn Outside>,
    /// Holds a download, and nothing else.
    folder: PathBuf,
    moment: Box<dyn Fn(&App) -> Moment>,
    clock: Clock,
    doing: Doing,
    /// A person pressed something and waits.
    asked: bool,
    /// The version that is about to take our place, if we put it there.
    bringing: Option<Version>,
    /// Ends the download that runs.
    stop: Arc<AtomicBool>,
    /// The app is quitting for it. Once is enough.
    left: bool,
    news: Option<News>,
}

impl EventEmitter<Leave> for Updater {}

impl Updater {
    pub fn new(
        mut kept: Updates,
        outside: Arc<dyn Outside>,
        folder: PathBuf,
        moment: Box<dyn Fn(&App) -> Moment>,
        clock: Clock,
        cx: &mut Context<Self>,
    ) -> Self {
        let news = kept.news();
        cx.spawn(async |me, cx| {
            cx.background_executor().timer(TRIAL).await;
            me.update(cx, |me, _| me.has_settled()).ok();
            while me.update(cx, Self::tick).is_ok() {
                cx.background_executor().timer(TICK).await;
            }
        })
        .detach();
        Self {
            kept,
            outside,
            folder,
            moment,
            clock,
            doing: Doing::Nothing,
            asked: false,
            bringing: None,
            stop: Arc::default(),
            left: false,
            news,
        }
    }

    /// This version stays, so what an update may have left behind can go.
    fn has_settled(&mut self) {
        self.kept.runs_well();
        if self.bringing.is_none() {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.kept.save_again();
        if self.doing.is_work() {
            return;
        }
        let now = (self.clock)();
        if self.outside.was_replaced() {
            self.asked = false;
            self.wait_for_a_good_moment(cx);
        } else if self.kept.next_look(now).is_some_and(|next| next <= now) {
            self.look(false, cx);
        }
    }

    // What there is to show.

    pub fn state(&self) -> State {
        self.kept.state()
    }
    pub fn doing(&self) -> Doing {
        self.doing
    }
    pub fn news(&self) -> Option<News> {
        self.news
    }
    pub fn can_install(&self) -> bool {
        self.outside.can_install(&self.folder)
    }
    pub fn comes_with_system(&self) -> bool {
        self.outside.comes_with_system()
    }
    pub fn is_asked(&self) -> bool {
        self.asked
    }
    /// Whether another version is in our place already, and only a restart is left.
    pub fn needs_restart(&self) -> bool {
        self.doing == Doing::Ready && self.bringing.is_none()
    }

    // What the user can do.

    pub fn allow(&mut self, yes: bool, cx: &mut Context<Self>) {
        self.kept.allow(yes);
        self.drop_if_unwanted();
        self.tick(cx);
        cx.notify();
    }

    pub fn set_by_itself(&mut self, on: bool, cx: &mut Context<Self>) {
        self.kept.set_by_itself(on);
        self.drop_if_unwanted();
        self.install_by_itself(cx);
        cx.notify();
    }

    pub fn skip(&mut self, version: Version, cx: &mut Context<Self>) {
        self.kept.skip(version);
        if !self.doing.is_work() {
            self.doing = Doing::Nothing;
        }
        cx.notify();
    }

    pub fn dismiss_news(&mut self, cx: &mut Context<Self>) {
        self.news = None;
        cx.notify();
    }

    /// The popup has opened or closed. What came of a press was for whoever pressed.
    pub fn popup_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        // An update may fail after the popup was closed. Then that is still to be read.
        let read = matches!(self.doing, Doing::Looked(_))
            || !shown && matches!(self.doing, Doing::Failed(_));
        if read {
            let was = std::mem::take(&mut self.doing);
            if was == Doing::Looked(Ok(Found::Newer)) {
                self.install_by_itself(cx);
            }
            cx.notify();
        }
        if shown {
            self.tick(cx);
        }
    }

    /// The app ends. If not for another version, this one has done its job, and must
    /// not be taken for one that crashed.
    pub fn quits(&mut self) {
        if !self.left {
            self.kept.runs_well();
        }
    }

    pub fn look(&mut self, asked: bool, cx: &mut Context<Self>) {
        let Some(url) = self.kept.look(asked, (self.clock)()) else {
            return;
        };
        self.asked = asked;
        self.doing = Doing::Looking;
        let outside = self.outside.clone();
        let (tell, answer) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let mut file = Vec::new();
            let done = outside.fetch(&url, LIMIT as u64, &mut file, &|_| ());
            let _ = tell.send(done.map(|()| file));
        });
        cx.spawn(async move |me, cx| {
            let answer = answer.await.unwrap_or(Err(Trouble::Server));
            me.update(cx, |me, cx| me.looked(answer, asked, cx)).ok();
        })
        .detach();
        cx.notify();
    }

    fn looked(&mut self, answer: Result<Vec<u8>, Trouble>, asked: bool, cx: &mut Context<Self>) {
        let now = (self.clock)();
        let found = answer.and_then(|file| {
            let found = self.kept.answer(&file, asked, now);
            found.map_err(|why| match why {
                Invalid::Unreadable | Invalid::Signature => Trouble::NotOurs,
                Invalid::Old | Invalid::Unknown => Trouble::Server,
            })
        });
        if found == Err(Trouble::Offline) {
            self.kept.no_answer(now);
        }
        // The user may have pressed "Update" meanwhile, for what was known before.
        if self.doing == Doing::Looking {
            self.doing = if asked {
                Doing::Looked(found)
            } else {
                Doing::Nothing
            };
        }
        if found == Ok(Found::Newer) && !asked {
            self.install_by_itself(cx);
        }
        cx.notify();
    }

    fn install_by_itself(&mut self, cx: &mut Context<Self>) {
        let wanted = self.kept.state().offer.is_some_and(|o| !o.by_hand);
        if wanted && self.may_by_itself() && !self.doing.is_work() && self.can_install() {
            self.install(false, cx);
        }
    }

    fn may_by_itself(&self) -> bool {
        let state = self.kept.state();
        state.allowed && state.by_itself
    }

    /// Whoever switches it off doesn't want the one that is about to come either.
    fn drop_if_unwanted(&mut self) {
        if self.bringing.is_none() || self.asked || self.may_by_itself() {
            return;
        }
        // A download clears up behind itself when it ends.
        self.stop.store(true, Relaxed);
        if self.doing == Doing::Ready {
            self.stop_bringing(Doing::Nothing);
        }
    }

    pub fn install(&mut self, asked: bool, cx: &mut Context<Self>) {
        // The two would share a folder.
        if matches!(self.doing, Doing::Fetching(_) | Doing::Ready) {
            return;
        }
        let Some(offer) = self.kept.state().offer else {
            return;
        };
        self.asked = asked;
        self.doing = Doing::Fetching(0);
        self.bringing = Some(offer.version);
        self.stop = Arc::default();
        let stop = self.stop.clone();
        let (tell, mut steps) = unbounded_channel();
        let (outside, folder) = (self.outside.clone(), self.folder.clone());
        std::thread::spawn(move || {
            let done = bring(&*outside, &offer, &folder, &stop, &tell);
            let _ = tell.send(Step::Done(done));
        });
        cx.spawn(async move |me, cx| {
            while let Some(step) = steps.recv().await {
                me.update(cx, |me, cx| me.take(step, cx)).ok();
            }
        })
        .detach();
        cx.notify();
    }

    fn take(&mut self, step: Step, cx: &mut Context<Self>) {
        match step {
            Step::Percent(n) => self.doing = Doing::Fetching(n),
            Step::Done(Ok(())) => {
                self.wait_for_a_good_moment(cx);
                self.drop_if_unwanted();
            }
            Step::Done(Err(why)) => {
                self.fail(why);
                // It was switched off and on again meanwhile.
                if self.stop.load(Relaxed) {
                    self.install_by_itself(cx);
                }
            }
        }
        cx.notify();
    }

    fn fail(&mut self, why: Trouble) {
        // Nobody asked, so nobody has to hear of it. Tomorrow is another day.
        self.stop_bringing(if self.asked {
            Doing::Failed(why)
        } else {
            Doing::Nothing
        });
    }

    fn stop_bringing(&mut self, now: Doing) {
        (self.bringing, self.doing) = (None, now);
        let _ = fs::remove_dir_all(&self.folder);
    }

    /// The user doesn't want to wait for a good moment, only for clips on their way.
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        self.asked = true;
        self.wait_for_a_good_moment(cx);
    }

    fn wait_for_a_good_moment(&mut self, cx: &mut Context<Self>) {
        self.doing = Doing::Ready;
        let asked = self.asked;
        cx.spawn(async move |me, cx| {
            // How long clips have been on their way without a break.
            let mut busy = Duration::ZERO;
            while !leaves(&me, asked, &mut busy, cx) {
                cx.background_executor().timer(pause(asked)).await;
            }
        })
        .detach();
        cx.notify();
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        let noted = match self.bringing {
            Some(version) => self.kept.installing(version).map_err(|_| Trouble::Disk),
            None => Ok(()),
        };
        match noted.and_then(|()| self.outside.hand_over(&self.folder)) {
            Ok(()) => {
                self.left = true;
                cx.emit(Leave);
            }
            Err(why) => {
                self.kept.not_installing();
                self.fail(why);
                cx.notify();
            }
        }
    }
}

/// How long to wait before looking again whether the moment is good.
fn pause(asked: bool) -> Duration {
    if asked { SOON } else { TICK }
}

/// Leaves if this is a good moment. True as well if there is nothing to wait for.
fn leaves(me: &WeakEntity<Updater>, asked: bool, busy: &mut Duration, cx: &mut AsyncApp) -> bool {
    // The popup is asked for its part of the answer, so nothing may be borrowed.
    let Some(me) = me.upgrade() else {
        return true;
    };
    cx.update(|cx| {
        let u = me.read(cx);
        // Another one waits if the user has become impatient since.
        if u.left || u.doing != Doing::Ready || u.asked != asked {
            return true;
        }
        let mut moment = (u.moment)(cx);
        *busy = if moment.busy {
            *busy + pause(asked)
        } else {
            Duration::ZERO
        };
        moment.busy &= *busy < LONGEST;
        let good = moment.is_good(asked, (u.clock)());
        if good {
            me.update(cx, |me, cx| me.leave(cx));
        }
        good
    })
}

/// A download that takes nothing more once nobody wants it.
struct Stoppable<'a> {
    file: File,
    stop: &'a AtomicBool,
}

impl Write for Stoppable<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.stop.load(Relaxed) {
            return Err(io::ErrorKind::Other.into());
        }
        self.file.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// Fetches, checks and unpacks. Nothing outside of the folder changes.
fn bring(
    outside: &dyn Outside,
    offer: &Offer,
    folder: &Path,
    stop: &AtomicBool,
    tell: &UnboundedSender<Step>,
) -> Result<(), Trouble> {
    let _ = fs::remove_dir_all(folder);
    let made = DirBuilder::new().mode(0o700).create(folder);
    made.map_err(|_| Trouble::Disk)?;
    let file = folder.join("download");
    let mut into = Stoppable {
        file: File::create_new(&file).map_err(|_| Trouble::Disk)?,
        stop,
    };
    let shown = std::cell::Cell::new(0);
    outside.fetch(&offer.url, offer.size, &mut into, &|n| {
        let percent = (n.min(offer.size) * 100 / offer.size) as u8;
        if shown.replace(percent) != percent {
            let _ = tell.send(Step::Percent(percent));
        }
    })?;
    if !offer.matches(&file).map_err(|_| Trouble::Disk)? {
        return Err(Trouble::NotOurs);
    }
    outside.prepare(&file, offer.version, folder)
}

/// What a program of ours says its version is. None if it doesn't run.
pub fn version_of(program: &Path) -> Option<Version> {
    let mut asked = Command::new(program);
    let said = asked.arg("--version").stdin(Stdio::null()).output().ok()?;
    let version = String::from_utf8(said.stdout).ok()?.trim().parse();
    version.ok().filter(|_| said.status.success())
}

/// What is new in the version that runs.
pub fn this_page() -> String {
    page(this_version())
}

pub fn this_version() -> Version {
    let version = env!("CARGO_PKG_VERSION").parse();
    version.expect("Cargo has checked it")
}
