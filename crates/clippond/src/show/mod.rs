//! Prints what the engine reports.

mod changes;
mod words;

pub use changes::Changes;
pub use words::pairing_error;

use clippond_core::{
    api::{DeviceState, PairingOffer, View},
    control::Reply,
    pairing::PairLink,
};
use words::{clip, clipboard, delivery, last_answer, name_of, notice, state};

/// For scripts. A pairing code has no business in their logs.
pub fn json(mut v: View) {
    v.pairing = None;
    print_json(&v);
}

pub fn json_devices(v: &View) {
    print_json(&v.devices);
}

pub fn json_reply(reply: Reply) {
    match reply {
        Reply::View(mut v) => {
            v.pairing = None;
            print_json(&Reply::View(v));
        }
        r => print_json(&r),
    }
}

fn print_json(v: &impl serde::Serialize) {
    println!(
        "{}",
        serde_json::to_string(v).expect("these always fit in JSON")
    );
}

pub fn status(v: &View) {
    let listening = match v.port {
        Some(p) => format!("listening on port {p}"),
        None => "not reachable, because it can't listen for connections".into(),
    };
    println!(
        "{}: {listening}{}",
        v.name,
        if v.paused { ", paused" } else { "" }
    );
    if let Some(why) = clipboard(&v.clipboard) {
        println!("{why}");
    }
    println!();
    devices(v);
    if let Some(l) = &v.last {
        println!();
        println!("Last clip: {}", clip(l, v));
        for (id, d) in &l.deliveries {
            println!("  {}: {}", name_of(v, id), delivery(*d));
        }
    }
    let notices: Vec<_> = v.notices.iter().map(|n| notice(&n.kind)).collect();
    if !notices.is_empty() {
        println!();
        for n in notices {
            println!("{n}");
        }
    }
}

pub fn devices(v: &View) {
    if v.devices.is_empty() {
        println!("No paired devices. To add one, run: clippond pair");
    }
    for d in &v.devices {
        println!("{}  {}  ID {}", d.name, state(d), &d.id.to_text()[..8]);
        if let Some(why) = d
            .reason
            .as_ref()
            .filter(|_| d.state != DeviceState::Connected)
        {
            println!("  {why}");
        }
        if d.state != DeviceState::Connected {
            println!("  {}", last_answer(d.last_contact_ms, now_ms()));
        }
        if d.has_older_clip {
            println!("  It has a clip too old to come over by itself. For it, run: clippond fetch");
        }
    }
}

fn now_ms() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |d| d.as_millis() as u64)
}

/// Shows the link and the code, or what has become of them.
pub fn offer(offer: &PairingOffer, before: Option<&PairingOffer>) {
    if before.is_some_and(|b| b.link == offer.link) && offer.code.is_none() {
        println!();
        println!("{SPENT}");
        return;
    }
    if before.is_some() {
        println!();
        println!("The old link and code no longer work. Here are new ones:");
    }
    println!("On the other device, use this link:");
    println!("{}", offer.link);
    match &offer.code {
        Some(code) => {
            println!("Or this code: {code}");
            let addrs = offer
                .link
                .parse::<PairLink>()
                .map(|l| l.addrs)
                .unwrap_or_default();
            if let Some(a) = addrs.first() {
                println!("  with: clippond join {}", a.addr);
            }
        }
        None => println!("{SPENT}"),
    }
    println!("Waiting. Press Ctrl+C to give up.");
}

const SPENT: &str = "The code was entered wrongly three times, so it no longer works. The link \
                     above still does. For a new code, press Ctrl+C and run: clippond pair";
