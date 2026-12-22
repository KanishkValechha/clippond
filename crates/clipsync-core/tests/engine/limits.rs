//! Sizes, intervals and files: what is promised about each of them.

use crate::{hostile::*, *};
use clipsync_clipboard::Format;
use clipsync_core::{
    api::NotSent,
    wire::{self, Msg},
};
use std::{collections::BTreeMap, fs};

/// Every file in a profile, by name.
fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap())
        .filter(|e| e.file_type().unwrap().is_file())
        .map(|e| {
            (
                e.file_name().into_string().unwrap(),
                fs::read(e.path()).unwrap(),
            )
        })
        .collect()
}
fn put_back(dir: &Path, all: &BTreeMap<String, Vec<u8>>) {
    fs::remove_dir_all(dir).unwrap();
    fs::create_dir(dir).unwrap();
    for (name, data) in all {
        fs::write(dir.join(name), data).unwrap();
    }
}

/// The settings can't be read, so nobody knows whether the user had paused. The
/// process may die at any moment after that, and the next start must not take
/// what is missing for a first run.
#[tokio::test(start_paused = true)]
async fn damaged_settings_stay_paused_through_two_starts() {
    for damaged in [
        "",
        "{\"paused\": fal",
        "[]",
        "{}",
        "{\"name\":\"x\",\"port\":7}",
    ] {
        let lab = Lab::new(&["alpha", "beta"], false);
        let dir = lab.path(0);
        fs::write(dir.join("settings.json"), damaged).unwrap();
        for start in 1..=2 {
            let a = lab.start(0).await;
            // As the disk is before anything else has had a chance to run.
            let left = files(&dir);
            assert!(a.view().paused, "{damaged:?}, start {start}");
            a.host.power_off();
            drop(a);
            sleep(secs(1)).await;
            put_back(&dir, &left);
        }
    }
}

/// Without that file we only know less about what is on the clipboard.
#[tokio::test(start_paused = true)]
async fn the_last_clip_file_is_not_needed() {
    for broken in ["a folder", "rubbish"] {
        let lab = Lab::new(&["alpha", "beta"], false);
        let path = lab.path(0).join("last-clip.json");
        match broken {
            "rubbish" => fs::write(&path, "{").unwrap(),
            _ => fs::create_dir_all(path.join("x")).unwrap(),
        }
        let d = lab.all().await;
        d[1].copy("one");
        d[0].until_text("one", ms(50)).await;
        d[0].copy("two");
        d[1].until_text("two", ms(50)).await;
        sleep(secs(1)).await;
        assert!(d[0].view().notices.is_empty(), "{broken}");
    }
}

/// Nobody but the clipboard gets to see a clip. Not the control socket, which
/// carries the view and the events, and not the disk.
#[tokio::test(start_paused = true)]
async fn clips_leave_no_trace() {
    let lab = Lab::new(&["alpha", "beta", "gamma"], false);
    let d = lab.all().await;
    let mut said = Vec::new();
    let mut events: Vec<_> = d.iter().map(|d| d.engine.events()).collect();
    let mut traces = Vec::new();
    for i in 0..60_u64 {
        let text = format!("https://example.org/tr4ce-{i}");
        let image = png(300 << 10, i);
        let data = match i % 4 {
            0 => ClipData::text(&text),
            1 => ClipData::text(&text).with(Format::Html, format!("<b>{text}</b>")),
            2 => ClipData::png(image.clone()),
            _ => ClipData::text(text.repeat(12_000)),
        };
        let hash = clipsync_core::clip::content_hash(&data);
        let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        let list = format!("{:?}", &hash[..8]).replace(['[', ']', ' '], "");
        traces.extend([hash.to_vec(), hex.into_bytes(), list.into_bytes()]);
        traces.push(image[100..132].to_vec());
        let from = &d[i as usize % 3];
        from.clip.user_copy(data.clone());
        for to in d.iter().filter(|to| to.id != from.id) {
            to.until_clip("a clip", secs(1), |c| c.len() == data.len())
                .await;
        }
        if i % 10 == 9 {
            from.send(Command::SetPaused { paused: true });
            sleep(ms(20)).await;
            from.send(Command::SetPaused { paused: false });
        }
        for d in &d {
            said.push(serde_json::to_vec(&*d.view()).unwrap());
            said.push(format!("{:?}", d.view()).into_bytes());
        }
    }
    for e in &mut events {
        while let Ok(e) = e.try_recv() {
            said.push(serde_json::to_vec(&e).unwrap());
        }
    }
    sleep(secs(70)).await;
    for d in &d {
        d.send(Command::Shutdown);
        timeout(secs(2), d.engine.stopped()).await.unwrap();
    }
    for i in 0..3 {
        let all = files(&lab.path(i));
        assert!(all.contains_key("last-clip.json") && all.contains_key("settings.json"));
        said.extend(all.into_values());
    }
    traces.push(b"tr4ce".to_vec());
    traces.push(b"example.org".to_vec());
    println!("{} pieces, {} traces", said.len(), traces.len());
    let everything = said.join(&b'\n');
    let short: std::collections::HashMap<&[u8], &Vec<u8>> =
        traces.iter().map(|t| (&t[..5.min(t.len())], t)).collect();
    // Compared by their first bytes, or this would take minutes.
    for w in everything.windows(5) {
        if let Some(t) = short.get(w) {
            let at = w.as_ptr() as usize - everything.as_ptr() as usize;
            assert!(
                !everything[at..].starts_with(t),
                "found {:?}",
                String::from_utf8_lossy(t)
            );
        }
    }
}

/// One byte on either side of every size at which something changes.
#[tokio::test(start_paused = true)]
async fn clips_of_every_size_arrive_whole() {
    let (_lab, a, b) = pair_up().await;
    for limit in [wire::INLINE_MAX, wire::PUSH_MAX, wire::CLIP_MAX] {
        for size in [limit - 1, limit, limit + 1] {
            let text = "x".repeat(size as usize - 1);
            let before = b.arrivals();
            let mut same = vec![ClipData::text(format!("{text}y"))];
            // In two parts, as only the sum counts. Beyond the largest size the
            // text would go alone.
            if size <= wire::CLIP_MAX {
                same.push(ClipData::text("z").with(Format::Html, text));
            }
            for data in same {
                a.clip.user_copy(data.clone());
                if size > wire::CLIP_MAX {
                    let too_large = NoticeKind::NotSent {
                        why: NotSent::TooLarge,
                    };
                    a.until("saying so", secs(1), |v| {
                        v.notices.iter().any(|n| n.kind == too_large)
                    })
                    .await;
                    sleep(secs(5)).await;
                    assert_eq!(b.arrivals(), before, "{size}");
                } else {
                    b.until_clip(&format!("{size} bytes"), secs(2), |c| *c == data)
                        .await;
                    a.until_delivery(&b, Delivery::OnClipboard, secs(1)).await;
                }
            }
        }
    }
}

/// The same from a device that doesn't keep to the limits.
#[tokio::test(start_paused = true)]
async fn clips_over_the_limit_are_refused_unseen() {
    let (_lab, a, _b, host, me) = with_raw().await;
    let mut raw = Raw::connect(&host, &me, &a, false).await;
    let mut at = 0;
    for (sizes, welcome) in [
        (vec![(1, wire::CLIP_MAX)], true),
        (vec![(1, 1), (2, wire::CLIP_MAX - 1)], true),
        (vec![(1, wire::CLIP_MAX + 1)], false),
        (vec![(1, 1), (2, wire::CLIP_MAX)], false),
        (vec![(1, u64::MAX), (2, 2)], false),
    ] {
        at += 1;
        let (meta, mut c) = clip_of(me.id, &ClipData::text("x"), at);
        c.parts = sizes
            .iter()
            .map(|&(format, size)| wire::Part { format, size })
            .collect();
        raw.write(Msg::Clip(c)).await;
        let answer = async {
            loop {
                match raw.read().await.unwrap() {
                    Msg::Want(w) if w.id == meta.id.0 => return true,
                    Msg::Ack(a) if a.id == meta.id.0 => {
                        assert_eq!(a.kind, wire::AckKind::Refused as i32);
                        return false;
                    }
                    _ => {}
                }
            }
        };
        assert_eq!(
            timeout(secs(1), answer).await.unwrap(),
            welcome,
            "{sizes:?}"
        );
    }
}

/// How often a quiet device is asked for proof of life.
#[tokio::test(start_paused = true)]
async fn a_battery_makes_heartbeats_rarer() {
    let lab = Lab::new(&["alpha", "raw"], false);
    let a = lab.start(0).await;
    let mut raw = Raw::connect(&lab.host(1), &key(&lab, 1), &a, false).await;
    for (on_battery, every) in [(false, secs(3)), (true, secs(15)), (false, secs(3))] {
        a.send(Command::OnBattery { on_battery });
        let mut last = None::<Instant>;
        let mut gaps = Vec::new();
        while gaps.len() < 6 {
            if let Msg::Ping(p) = raw.read().await.unwrap() {
                gaps.extend(last.replace(Instant::now()).map(|t| t.elapsed()));
                raw.write(Msg::Pong(p)).await;
            }
        }
        // The first may still be by the old interval.
        assert!(
            gaps[1..]
                .iter()
                .all(|g| *g >= every && *g < every + ms(100)),
            "{gaps:?}"
        );
        assert_eq!(
            find(&a.view(), key(&lab, 1).id).unwrap().state,
            DeviceState::Connected
        );
    }
}

/// A new key would be a new device that nobody trusts, so a damaged one is not
/// replaced without a word.
#[tokio::test(start_paused = true)]
async fn a_damaged_key_is_an_error_and_is_left_alone() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let path = lab.path(0).join("device.key");
    let good = fs::read(&path).unwrap();
    let mut flipped = good.clone();
    flipped[3] ^= 0x40;
    let longer = [&good[..], b"x"].concat();
    for bad in [
        &b""[..],
        b"not a key",
        &good[..good.len() / 2],
        &flipped,
        &longer,
    ] {
        fs::write(&path, bad).unwrap();
        let (config, _) = lab.config(0, 0);
        let e = Engine::start(config).await.err().expect("an error");
        assert_eq!(e.kind(), std::io::ErrorKind::InvalidData);
        assert!(e.to_string().contains("damaged key file"), "{e}");
        assert_eq!(fs::read(&path).unwrap(), bad);
    }
    fs::write(&path, &good).unwrap();
    assert_eq!(lab.start(0).await.view().me, lab.ids[0]);
}
