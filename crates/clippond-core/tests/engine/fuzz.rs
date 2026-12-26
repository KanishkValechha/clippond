//! Damaged messages, for the decoder and for a live connection.

use crate::raw::{Raw, clip_of, with_raw};
use crate::*;
use clippond_core::{
    clip::ClipMeta,
    identity::Identity,
    wire::{self, Msg},
};

fn fuzz_for() -> Duration {
    let s = std::env::var("CLIPPOND_FUZZ_SECS")
        .ok()
        .and_then(|s| s.parse().ok());
    secs(s.unwrap_or(3))
}

/// Correct messages of every kind, to damage.
fn samples(me: DeviceId) -> Vec<Vec<u8>> {
    let text = ClipData::text("some text to damage");
    let (_, mut small) = clip_of(me, &text, 1);
    small.inline = Some(Bytes::from_static(b"some text to damage"));
    let (_, big) = clip_of(me, &ClipData::png(png(400 << 10, 1)), 2);
    let member = wire::Member {
        id: vec![9; 32],
        name: "someone".into(),
        addrs: vec!["10.0.0.9:1".into()],
        // Never higher than a real one, so that B stays paired.
        epoch: 1,
        ..Default::default()
    };
    [
        Msg::Hello(wire::Hello {
            name: "raw".into(),
            session: 7,
            ..Default::default()
        }),
        Msg::Clip(small),
        Msg::Clip(big),
        Msg::Want(wire::Want { id: vec![1; 16] }),
        Msg::Want(wire::Want { id: Vec::new() }),
        Msg::Chunk(wire::Chunk {
            offset: 0,
            data: png(5000, 3),
        }),
        Msg::Ack(wire::Ack {
            id: vec![1; 16],
            kind: 1,
            ..Default::default()
        }),
        Msg::Ping(wire::Ping {
            nonce: 1,
            clock_ms: 2,
            clip: None,
        }),
        Msg::Pong(wire::Ping {
            nonce: 1,
            clock_ms: 2,
            clip: None,
        }),
        Msg::Members(wire::Members { list: vec![member] }),
        Msg::Status(wire::Status {
            paused: false,
            name: "raw".into(),
            addrs: Vec::new(),
        }),
        Msg::Goodbye(wire::Goodbye { reason: 3 }),
    ]
    .into_iter()
    .map(|m| wire::encode(m).to_vec())
    .collect()
}

fn damage(b: &mut Vec<u8>, next: &mut impl FnMut() -> u64) {
    for _ in 0..1 + next() % 4 {
        let at = next() as usize % b.len().max(1);
        match next() % 5 {
            0 => b[at] = next() as u8,
            1 => b[at] ^= 1 << (next() % 8),
            2 => b.truncate(at.max(1)),
            3 => b.insert(at, next() as u8),
            _ => {
                let more: Vec<_> = b[at..].iter().take(next() as usize % 64).copied().collect();
                b.splice(at..at, more);
            }
        }
    }
}

#[test]
fn fuzz_the_decoder() {
    let mut next = noise(seed());
    let good = samples(Identity::generate().id);
    let end = std::time::Instant::now() + fuzz_for();
    let mut n = 0u64;
    while std::time::Instant::now() < end {
        for _ in 0..1000 {
            let mut b = if next().is_multiple_of(4) {
                (0..1 + next() % 200).map(|_| next() as u8).collect()
            } else {
                good[next() as usize % good.len()][4..].to_vec()
            };
            damage(&mut b, &mut next);
            if let Ok(Some(Msg::Clip(c))) = wire::decode(b.into())
                && let Some(m) = ClipMeta::from_wire(&c)
            {
                assert!(m.parts.iter().all(|(_, n)| *n <= wire::CLIP_MAX));
                if let Some(all) = c.inline {
                    let _ = m.assemble(all);
                }
            }
            n += 1;
        }
    }
    println!("{n} frames");
}

#[tokio::test]
async fn fuzz_a_live_connection() {
    let mut next = noise(seed());
    let (_lab, a, b, host, me) = with_raw().await;
    let good = samples(me.id);
    let end = Instant::now() + fuzz_for();
    let (mut frames, mut connections) = (0u64, 0u64);
    while Instant::now() < end {
        connections += 1;
        let mut raw = Raw::connect(&host, &me, &a, next().is_multiple_of(2)).await;
        for _ in 0..1 + next() % 50 {
            let mut body = good[next() as usize % good.len()][4..].to_vec();
            if !next().is_multiple_of(3) {
                damage(&mut body, &mut next);
            }
            let mut frame = (body.len() as u32).to_be_bytes().to_vec();
            frame.extend(body);
            // Now and then the framing itself is damaged too.
            if next().is_multiple_of(20) {
                damage(&mut frame, &mut next);
            }
            raw.bytes(&frame).await;
            frames += 1;
        }
        // Reading lets the engine finish, and shows that it is still there.
        let _ = raw.answers().await;
        if connections % 50 == 0 {
            let text = format!("still working {connections}");
            // Fuzzed stamps may lie in the future, but a new copy beats them.
            a.copy(&text);
            b.until_text(&text, secs(5)).await;
            assert_eq!(a.sees(&b).state, DeviceState::Connected);
        }
    }
    println!("{frames} frames on {connections} connections");
    a.copy("the end");
    b.until_text("the end", secs(5)).await;
}
