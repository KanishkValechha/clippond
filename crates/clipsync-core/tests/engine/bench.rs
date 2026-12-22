//! Speed over real loopback TCP, from one fake clipboard to the other. Run in
//! release mode on a quiet machine:
//!
//! `cargo test --release -p clipsync-core --test engine bench -- --ignored --nocapture`

use crate::{
    tcp::{Proc, free_port, profiles},
    *,
};
use clipsync_core::{net::TcpNet, testing::Shaper};
use tokio::net::{TcpListener, TcpStream};

/// The time from copying to being written, measured on both sides' own
/// threads so that the test's wakeups don't count.
async fn measure(a: &Proc, b: &Proc, n: usize, gap: Duration, make: impl Fn(u64) -> ClipData) {
    let mut events = b.engine.events();
    let mut times = Vec::with_capacity(n);
    let mut confirmed = Vec::with_capacity(n);
    let mut sender = a.engine.events();
    let mut size = 0;
    for i in 0..n {
        let data = make(i as u64);
        size = data.len();
        let start = std::time::Instant::now();
        a.clip.user_copy(data);
        timeout(secs(10), until_stage(&mut events, Stage::Written))
            .await
            .unwrap();
        times.push(b.clip.last_write().unwrap() - start);
        timeout(secs(10), until_stage(&mut sender, Stage::Confirmed))
            .await
            .unwrap();
        confirmed.push(start.elapsed());
        sleep(gap).await;
    }
    let show = |what: &str, mut t: Vec<Duration>| {
        t.sort();
        let at = |p: usize| t[(t.len() * p / 100).min(t.len() - 1)];
        println!(
            "{size:>9} bytes x{n:<5} {what:<10} median {:>9.3?}  p95 {:>9.3?}  p99 {:>9.3?}  max {:>9.3?}",
            at(50),
            at(95),
            at(99),
            t[t.len() - 1]
        );
    };
    show("written", times);
    show("confirmed", confirmed);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "a benchmark, run it by hand in release mode"]
async fn bench() {
    let port = free_port();
    let dir = profiles(port);
    let a = Proc::start(&dir.path().join("alpha"), port);
    let b = Proc::start(&dir.path().join("beta"), 0);
    a.until_connected(secs(5)).await;
    b.until_connected(secs(5)).await;
    sleep(ms(500)).await;
    // Back to back, and then with the threads asleep in between, as when a
    // person copies.
    measure(&a, &b, 1000, ms(0), |i| {
        ClipData::text(format!("clip number {i:0>88}"))
    })
    .await;
    measure(&a, &b, 1000, ms(10), |i| {
        ClipData::text(format!("clip with gap {i:0>86}"))
    })
    .await;
    measure(&a, &b, 100, ms(20), |i| ClipData::png(png(2 << 20, i + 1))).await;
    measure(&a, &b, 100, ms(20), |i| {
        ClipData::png(png(10 << 20, i + 1000))
    })
    .await;
}

/// From every connection breaking to being connected again, over real loopback
/// TCP through a proxy that the test can cut.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a benchmark, run it by hand in release mode"]
async fn reconnect_bench() {
    let port = free_port();
    let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dir = profiles(port);
    let shaper = Shaper::new();
    let through = PathAddr::lan(proxy.local_addr().unwrap());
    introduce(&[
        (&dir.path().join("alpha"), "alpha", vec![through]),
        (&dir.path().join("beta"), "beta", Vec::new()),
    ])
    .unwrap();
    let cable = shaper.clone();
    tokio::spawn(async move {
        loop {
            let (from, _) = proxy.accept().await.unwrap();
            let cable = cable.clone();
            tokio::spawn(async move {
                let to = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
                from.set_nodelay(true).unwrap();
                to.set_nodelay(true).unwrap();
                cable.join(from, to).await;
            });
        }
    });
    let start = async |name: &str, port: u16, quiet: bool| {
        let clip = Arc::new(FakeClipboard::new());
        let mut c = config(
            &dir.path().join(name),
            clip,
            Arc::new(TcpNet::default()),
            TestClock::new(0),
        );
        c.listen = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        c.timings.settled = Duration::ZERO;
        // Only one side's address leads through the proxy.
        c.advertise = quiet.then(Vec::new);
        Engine::start(c).await.unwrap()
    };
    let _a = start("alpha", port, true).await;
    let b = start("beta", 0, true).await;
    let mut events = b.events();
    let mut times = Vec::new();
    let mut until = async |want: DeviceState| {
        timeout(secs(5), async {
            loop {
                match events.recv().await.unwrap() {
                    Event::DeviceState { state, .. } if state == want => return,
                    _ => {}
                }
            }
        })
        .await
        .unwrap()
    };
    until(DeviceState::Connected).await;
    for _ in 0..300 {
        sleep(ms(20)).await;
        let start = std::time::Instant::now();
        shaper.cut();
        until(DeviceState::Reconnecting).await;
        until(DeviceState::Connected).await;
        times.push(start.elapsed());
    }
    times.sort();
    let at = |p: usize| times[times.len() * p / 100];
    println!(
        "reconnect x{} median {:.3?}  p95 {:.3?}  p99 {:.3?}",
        times.len(),
        at(50),
        at(95),
        at(99)
    );
}
