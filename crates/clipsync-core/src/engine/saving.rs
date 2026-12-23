//! Writing what must survive a restart to the profile folder.

use super::Core;
use crate::{api::NoticeKind, lock, store::Store};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    sync::Notify,
    time::{Instant, sleep_until, timeout},
};

pub(super) const DEVICES: &str = "devices.json";
pub(super) const SETTINGS: &str = "settings.json";
pub(super) const LAST_CLIP: &str = "last-clip.json";

/// The profile folder, and what has yet to be written to it.
pub(super) struct Saver {
    store: Store,
    unsaved: Notify,
    unsaved_details: Notify,
    unsaved_clip: Notify,
    /// Held while writing, so that an older copy can't be written last.
    pub(super) writing: Mutex<()>,
    writing_clip: Mutex<()>,
    failed: AtomicBool,
}

impl Saver {
    pub(super) fn new(store: Store) -> Self {
        Self {
            store,
            unsaved: Notify::new(),
            unsaved_details: Notify::new(),
            unsaved_clip: Notify::new(),
            writing: Mutex::new(()),
            writing_clip: Mutex::new(()),
            failed: AtomicBool::new(false),
        }
    }

    /// Has the newest state written soon, for as long as that takes.
    pub(super) fn save_soon(&self) {
        self.unsaved.notify_one();
    }

    /// The same for changes that can wait.
    pub(super) fn save_details_later(&self) {
        self.unsaved_details.notify_one();
    }

    pub(super) fn save_clip_soon(&self) {
        self.unsaved_clip.notify_one();
    }
}

impl Core {
    /// Waits for the disk. False if it failed, which the user is told.
    pub(super) fn save_now(&self) -> bool {
        let _one_at_a_time = lock(&self.saver.writing);
        let members = self.members.read().clone();
        let settings = lock(&self.settings).clone();
        let devices = self.saver.store.save(DEVICES, &members);
        let saved = self
            .saver
            .store
            .save(SETTINGS, &settings)
            .and(devices)
            .is_ok();
        let failed_before = self.saver.failed.swap(!saved, Relaxed);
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
    pub(super) fn save_clip(&self) {
        let _one_at_a_time = lock(&self.saver.writing_clip);
        let clip = lock(&self.sync).to_remember(self.clock.wall_ms(), self.clock.boot_ms());
        let _ = self.saver.store.save_unsynced(LAST_CLIP, &clip);
    }
}

pub(super) async fn save_loop(core: Arc<Core>) {
    const RETRY: Duration = Duration::from_secs(5);
    /// What devices say about themselves is saved this often at most.
    const DETAILS: Duration = Duration::from_secs(60);
    let mut last = None::<Instant>;
    loop {
        tokio::select! {
            () = core.saver.unsaved.notified() => {}
            () = async {
                core.saver.unsaved_details.notified().await;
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
            let _ = timeout(RETRY, core.saver.unsaved.notified()).await;
        }
        last = Some(Instant::now());
    }
}

pub(super) async fn save_clip_loop(core: Arc<Core>) {
    loop {
        core.saver.unsaved_clip.notified().await;
        let me = core.clone();
        let _ = core.runtime.spawn_blocking(move || me.save_clip()).await;
    }
}
