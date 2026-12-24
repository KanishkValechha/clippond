//! News for `clipsync watch`.

use super::words::{clip, clipboard, delivery, name_of, notice, state};
use clipsync_core::{
    api::{Delivery, Device},
    control::Reply,
    identity::DeviceId,
};
use std::collections::HashMap;

/// Prints each piece of news once.
#[derive(Default)]
pub struct Changes {
    clipboard: Option<String>,
    states: HashMap<DeviceId, String>,
    clip: String,
    deliveries: HashMap<DeviceId, String>,
    last_notice: u64,
}

impl Changes {
    pub fn print(&mut self, reply: Reply) {
        let Reply::View(v) = reply else { return };
        let access = clipboard(&v.clipboard);
        if access != self.clipboard {
            println!(
                "{}",
                access
                    .as_deref()
                    .unwrap_or("The clipboard can be read again.")
            );
            self.clipboard = access;
        }
        for d in &v.devices {
            // The round trip changes all the time and is no news.
            let s = state(&Device {
                rtt_us: None,
                ..d.clone()
            });
            if self
                .states
                .insert(d.id, s.clone())
                .is_none_or(|old| old != s)
            {
                println!("{}: {s}", d.name);
            }
        }
        self.states
            .retain(|id, _| v.devices.iter().any(|d| d.id == *id));
        if let Some(l) = &v.last {
            let key = format!("{:?}{}", l.id, l.at_ms);
            if self.clip != key {
                self.clip = key;
                self.deliveries.clear();
                println!("New clip: {}", clip(l, &v));
            }
            for (id, d) in &l.deliveries {
                let s = match d {
                    Delivery::Sending { .. } => "sending".into(),
                    d => delivery(*d),
                };
                if self
                    .deliveries
                    .insert(*id, s.clone())
                    .is_none_or(|old| old != s)
                {
                    println!("  {}: {s}", name_of(&v, id));
                }
            }
        }
        for n in v.notices.iter().filter(|n| n.id > self.last_notice) {
            println!("{}", notice(&n.kind));
        }
        self.last_notice = v
            .notices
            .iter()
            .map(|n| n.id)
            .fold(self.last_notice, u64::max);
    }
}
