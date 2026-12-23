//! What the user interface asks for, up to shutting down.

use super::{Core, Mdns};
use crate::{
    api::Command,
    lock,
    wire::{self, Leaving},
};
use std::{
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Duration,
};
use tokio::time::timeout;

impl Core {
    pub(super) async fn run_command(self: &Arc<Self>, c: Command) {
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
                self.saver.save_soon();
                self.tell_status();
            }
            Command::Probe => self.retry_all_now(false, Some(self.timings.send_timeout)),
            Command::NetworkChanged => self.network_changed(),
            Command::WillSleep => drop(self.fall_asleep()),
            Command::DidWake => self.woke(),
            Command::OnBattery { on_battery } => {
                self.on_battery.store(on_battery, Relaxed);
                self.retry_all_now(false, None);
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
        self.saver.save_soon();
        if paused {
            self.tell_status();
        }
        for p in self.all_peers() {
            if paused {
                p.pause(self);
            } else {
                p.greet_again(self);
            }
        }
        self.update_activity();
    }

    async fn shut_down(&self) {
        self.stopping.set();
        self.asleep.store(true, Relaxed);
        lock(&self.ui).pairing = None;
        self.discovery.quit.set();
        let connections: Vec<_> = self
            .all_peers()
            .iter()
            .flat_map(|p| p.say_goodbye(self, Leaving::Quitting, None))
            .collect();
        // The others hang up as soon as they hear it.
        let _ = timeout(Duration::from_millis(500), async {
            for c in connections {
                c.ended.wait().await;
            }
            if self.mdns != Mdns::Off {
                self.discovery.done.wait().await;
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

    pub(super) fn retry_all_now(&self, fresh: bool, probe: Option<Duration>) {
        for p in self.all_peers() {
            p.retry_now(self, fresh, probe);
        }
    }
}
