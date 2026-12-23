//! Clipboards that hang, fail, panic or fight back.

use crate::*;
use clipsync_clipboard::{
    Access, Activity, ClipId, EventSink, Format, Generation, Limits, ReadError, WriteError,
    WriteOutcome, fake::Behaviour,
};
use clipsync_core::api::{NotSent, RefusedBecause};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering::Relaxed},
};

/// Holds back change events, as polling does.
struct Late {
    inner: FakeClipboard,
    hold: Arc<AtomicBool>,
    held: Arc<Mutex<Vec<clipsync_clipboard::Event>>>,
    sink: Arc<Mutex<Option<EventSink>>>,
}

impl Late {
    fn release(&self) {
        self.hold.store(false, Relaxed);
        let held = std::mem::take(&mut *self.held.lock().unwrap());
        let sink = self.sink.lock().unwrap();
        for e in held {
            sink.as_ref().unwrap()(e);
        }
    }
}

impl Clipboard for Late {
    fn subscribe(&self, sink: EventSink) {
        *self.sink.lock().unwrap() = Some(sink);
        let (hold, held, sink) = (self.hold.clone(), self.held.clone(), self.sink.clone());
        self.inner.subscribe(Box::new(move |e| {
            if hold.load(Relaxed) {
                held.lock().unwrap().push(e);
            } else {
                sink.lock().unwrap().as_ref().unwrap()(e);
            }
        }));
    }
    fn access(&self) -> Access {
        self.inner.access()
    }
    fn read(&self, at: Generation, want: &[Format], l: Limits) -> Result<ClipData, ReadError> {
        self.inner.read(at, want, l)
    }
    fn write(
        &self,
        clip: &ClipData,
        id: ClipId,
        expected: Generation,
    ) -> Result<WriteOutcome, WriteError> {
        self.inner.write(clip, id, expected)
    }
    fn set_activity(&self, a: Activity) {
        self.inner.set_activity(a);
    }
}

#[tokio::test(start_paused = true)]
async fn the_users_own_copy_beats_an_arriving_clip() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let a = lab.start(0).await;
    let (mut c, d) = lab.config(1, 0);
    let late = Arc::new(Late {
        inner: d.clip.clone(),
        hold: Arc::default(),
        held: Arc::default(),
        sink: Arc::default(),
    });
    c.clipboard = late.clone();
    let b = d.with(Engine::start(c).await.unwrap());
    meet(&[&a, &b]).await;
    b.copy("earlier");
    a.until_text("earlier", ms(50)).await;

    // B's user copies, and before B notices, a clip arrives from A.
    late.hold.store(true, Relaxed);
    b.copy("mine");
    a.copy("theirs");
    a.until_delivery(
        &b,
        Delivery::Refused {
            reason: RefusedBecause::Newer,
        },
        secs(1),
    )
    .await;
    assert_eq!((b.text(), b.arrivals()), ("mine".into(), 0));
    late.release();
    a.until_text("mine", ms(50)).await;
    assert_eq!(b.text(), "mine");
}

#[tokio::test(start_paused = true)]
async fn a_clipboard_that_cannot_be_written_is_reported() {
    let (_lab, a, b) = pair_up().await;
    b.clip.set_behaviour(Behaviour {
        write_fails: true,
        ..Default::default()
    });
    a.copy("x");
    a.until_delivery(
        &b,
        Delivery::Refused {
            reason: RefusedBecause::Failed,
        },
        secs(1),
    )
    .await;
}

/// Runs on the real clock, since a stuck read blocks a real thread.
#[tokio::test(flavor = "multi_thread")]
async fn a_stuck_read_blocks_nothing_else() {
    let lab = Lab::new(&["alpha", "beta", "gamma"], false);
    let mut d = Vec::new();
    for i in 0..3 {
        d.push(
            lab.start_with(i, 0, |c| {
                c.inline_clipboard = None;
                // A frozen engine would be noticed well within the 2 seconds.
                c.timings.ping_every = ms(100);
                c.timings.ping_timeout = ms(500);
                c.timings.overdue = ms(400);
            })
            .await,
        );
    }
    meet(&d.iter().collect::<Vec<_>>()).await;
    let (a, b, c) = (&d[0], &d[1], &d[2]);
    let mut events = a.engine.events();
    b.clip.set_behaviour(Behaviour {
        never_answers: true,
        ..Default::default()
    });
    b.copy("stuck");
    sleep(ms(50)).await;
    for i in 0..10 {
        let text = format!("meanwhile {i}");
        a.copy(&text);
        c.until_text(&text, ms(300)).await;
        sleep(ms(100)).await;
    }
    while let Ok(e) = events.try_recv() {
        assert!(
            !matches!(e, Event::DeviceState { .. }),
            "B seemed to be gone"
        );
    }
    let why = NoticeKind::NotSent {
        why: NotSent::AppDidNotAnswer,
    };
    b.until("a notice", secs(3), |v| {
        v.notices.iter().any(|n| n.kind == why)
    })
    .await;
    // The stuck copy was the user's latest here, so nothing replaced it.
    b.clip.set_behaviour(Behaviour::default());
    a.copy("and then");
    b.until_text("and then", secs(1)).await;
}

/// Runs on the real clock, like the one above.
#[tokio::test(flavor = "multi_thread")]
async fn a_pause_does_not_wait_for_a_stuck_read() {
    let lab = Lab::new(&["alpha"], false);
    let a = lab.start_with(0, 0, |c| c.inline_clipboard = None).await;
    a.clip.set_behaviour(Behaviour {
        never_answers: true,
        ..Default::default()
    });
    a.copy("stuck");
    sleep(ms(200)).await;
    a.send(Command::SetPaused { paused: true });
    let start = std::time::Instant::now();
    while !a.clip.is_paused() {
        assert!(start.elapsed() < secs(1), "it waited for the read");
        sleep(ms(5)).await;
    }
}

/// Runs on the real clock, because the clipboard manager is a real thread.
#[tokio::test(flavor = "multi_thread")]
async fn two_clipboard_managers_cannot_fight_for_ever() {
    let lab = Lab::new(&["alpha", "beta"], false);
    let mut d = Vec::new();
    for i in 0..2 {
        d.push(lab.start_with(i, 0, |c| c.inline_clipboard = None).await);
        let rewrite: fn(&ClipData) -> ClipData =
            |c| ClipData::text(format!("{}!", c.as_text().unwrap_or_default()));
        d[i].clip.set_behaviour(Behaviour {
            rewrite: Some(rewrite),
            ..Default::default()
        });
    }
    meet(&d.iter().collect::<Vec<_>>()).await;
    d[0].copy("round");
    sleep(secs(1)).await;
    let count = || d[0].arrivals() + d[1].arrivals();
    let before = count();
    assert!(before < 12, "{before} writes");
    sleep(secs(1)).await;
    assert_eq!(count(), before, "still fighting");
    let looping = NoticeKind::NotSent {
        why: NotSent::RewriteLoop,
    };
    assert!(d.iter().any(|d| d.has_notice(|n| *n == looping)));
}

/// The clipboard runs other people's code. The first copy after it broke down
/// has to work, on the clipboard's own thread as well.
#[tokio::test(flavor = "multi_thread")]
async fn a_clipboard_that_panics_is_used_again() {
    for inline in [Some(Duration::ZERO), None] {
        let lab = Lab::new(&["alpha", "beta"], false);
        let mut d = Vec::new();
        for i in 0..2 {
            d.push(lab.start_with(i, 0, |c| c.inline_clipboard = inline).await);
        }
        let (a, b) = (&d[0], &d[1]);
        meet(&[a, b]).await;
        let broken = |v: &View| {
            v.notices
                .iter()
                .any(|n| n.kind == NoticeKind::ClipboardFailed)
        };
        let panics = || Behaviour {
            panics: true,
            ..Default::default()
        };
        // While reading,
        a.clip.set_behaviour(panics());
        a.copy("lost");
        a.until("a notice", secs(1), broken).await;
        a.copy("one");
        b.until_text("one", secs(1)).await;
        // and while writing.
        b.clip.set_behaviour(panics());
        a.copy("not written");
        b.until("a notice", secs(1), broken).await;
        a.until_delivery(
            b,
            Delivery::Refused {
                reason: RefusedBecause::Failed,
            },
            secs(1),
        )
        .await;
        a.copy("two");
        b.until_text("two", secs(1)).await;
    }
}
