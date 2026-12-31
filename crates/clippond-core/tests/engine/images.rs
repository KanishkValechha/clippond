//! Large clips on the second connection.

use crate::*;
use clippond_core::testing::Mode;

const MB: usize = 1 << 20;

async fn until_image(d: &Dev, want: &Bytes, limit: Duration) -> Duration {
    d.until_clip("the image", limit, |c| {
        c.get(clippond_clipboard::Format::Png)
            .is_some_and(|b| b == want)
    })
    .await
}

#[tokio::test(start_paused = true)]
async fn images_arrive_whole_and_once() {
    let (_lab, a, b) = pair_up().await;
    // The last one is too large to push, so B has to ask for it.
    for (i, size) in [300 << 10, 2 * MB, 10 * MB, 12 * MB]
        .into_iter()
        .enumerate()
    {
        let image = png(size, i as u64);
        a.clip.user_copy(ClipData::png(image.clone()));
        until_image(&b, &image, secs(5)).await;
        a.until_delivery(&b, Delivery::OnClipboard, secs(1)).await;
        assert_eq!(b.arrivals(), i + 1);
        assert_eq!(
            b.view().last.as_ref().unwrap().dimensions,
            Some((1024, 768))
        );
    }
}

#[tokio::test(start_paused = true)]
async fn an_image_shows_honest_progress() {
    let (_lab, a, b) = pair_up().await;
    let route = a.host.routes().remove(0);
    route.set_rate(Some(50_000_000));
    let image = png(10 * MB, 1);
    a.clip.user_copy(ClipData::png(image.clone()));
    let mut seen = Vec::new();
    while b.arrivals() == 0 {
        sleep(ms(50)).await;
        if let Some(Delivery::Sending { sent, total }) = a.delivery(&b) {
            assert_eq!(total, image.len() as u64);
            seen.push(sent);
        }
    }
    assert!(seen.is_sorted() && seen.len() > 20, "{seen:?}");
    // It counts what has arrived, not what was handed to the network.
    assert!(seen[seen.len() / 2] < 7 * MB as u64, "{seen:?}");
}

/// So that an update can wait until nothing would be broken off.
#[tokio::test(start_paused = true)]
async fn both_sides_are_busy_until_an_image_has_arrived() {
    let (_lab, a, b) = pair_up().await;
    sleep(secs(1)).await;
    let busy = || (a.engine.is_busy(), b.engine.is_busy());
    assert_eq!(busy(), (false, false));
    a.host.routes().remove(0).set_rate(Some(50_000_000));
    let image = png(10 * MB, 1);
    a.clip.user_copy(ClipData::png(image.clone()));
    sleep(ms(500)).await;
    assert_eq!(busy(), (true, true));
    until_image(&b, &image, secs(5)).await;
    a.until_delivery(&b, Delivery::OnClipboard, secs(1)).await;
    sleep(ms(100)).await;
    assert_eq!(busy(), (false, false));
    // What waits for a device that is away can wait for us as well.
    b.host.power_off();
    a.until_lost(&b, secs(30)).await;
    a.copy("for later");
    sleep(secs(1)).await;
    assert!(!a.engine.is_busy());
}

/// Checking a large image takes a few milliseconds, and nobody has it until then.
#[tokio::test(start_paused = true)]
async fn an_image_that_is_being_checked_is_still_on_its_way() {
    let (_lab, a, b) = pair_up().await;
    sleep(secs(1)).await;
    let image = png(10 * MB, 1);
    let (engine, clip) = (b.engine.clone(), b.clip.clone());
    // The time of this test, which stands still while the image is checked.
    let time = tokio::runtime::Handle::current();
    let watch = std::thread::spawn(move || {
        let _time = time.enter();
        while !engine.is_busy() {}
        while engine.is_busy() {}
        clip.contents()
    });
    a.clip.user_copy(ClipData::png(image.clone()));
    until_image(&b, &image, secs(5)).await;
    let when_calm = watch.join().unwrap();
    assert!(when_calm == b.clip.contents(), "it was calm too early");
}

#[tokio::test(start_paused = true)]
async fn text_does_not_wait_for_an_image() {
    let (_lab, a, b) = pair_up().await;
    let route = a.host.routes().remove(0);
    route.set_rate(Some(50_000_000));
    route.set_delay(ms(3));
    let mut times = Vec::new();
    for i in 0..40 {
        a.clip.user_copy(ClipData::png(png(10 * MB, i)));
        sleep(ms(200 + i * 20)).await;
        assert!(matches!(a.delivery(&b), Some(Delivery::Sending { .. })));
        let text = format!("text {i}");
        // From either side, while the line is full.
        let (from, to) = if i % 2 == 0 { (&a, &b) } else { (&b, &a) };
        from.copy(&text);
        times.push(to.until_text(&text, secs(2)).await);
        sleep(secs(1)).await;
    }
    times.sort();
    println!("median {:?}, slowest {:?}", times[20], times[39]);
    assert!(times[37] < ms(100), "{times:?}");
}

#[tokio::test(start_paused = true)]
async fn a_newer_copy_replaces_an_image_on_its_way() {
    let (_lab, a, b) = pair_up().await;
    a.host.routes()[0].set_rate(Some(50_000_000));
    a.clip.user_copy(ClipData::png(png(10 * MB, 1)));
    sleep(ms(500)).await;
    let second = png(MB, 2);
    a.clip.user_copy(ClipData::png(second.clone()));
    // Finishing the first would take over a second.
    until_image(&b, &second, ms(400)).await;
    sleep(secs(10)).await;
    assert_eq!(b.arrivals(), 1);

    // A copy on the receiving side stops it too.
    a.clip.user_copy(ClipData::png(png(10 * MB, 3)));
    sleep(ms(500)).await;
    b.copy("changed my mind");
    a.until_text("changed my mind", ms(100)).await;
    // What is left of it does not keep the line busy either.
    sleep(ms(200)).await;
    let before = a.host.routes()[0].carried();
    sleep(secs(10)).await;
    let more = a.host.routes()[0].carried() - before;
    println!("{more} bytes more");
    assert!(more < 10_000, "{more}");
    assert_eq!((b.arrivals(), b.text()), (1, "changed my mind".into()));
}

#[tokio::test(start_paused = true)]
async fn a_stuck_transfer_starts_over() {
    let (_lab, a, b) = pair_up().await;
    let route = a.host.routes().remove(0);
    route.set_rate(Some(50_000_000));
    let image = png(10 * MB, 1);
    a.clip.user_copy(ClipData::png(image.clone()));
    sleep(ms(500)).await;
    route.freeze_busiest();
    route.set_rate(None);
    let took = until_image(&b, &image, secs(6)).await;
    println!("recovered after {took:?}");
    // The other connection was fine all along.
    assert_eq!(a.sees(&b).state, DeviceState::Connected);
    sleep(secs(30)).await;
    assert_eq!(b.arrivals(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_very_slow_line_still_delivers() {
    let (_lab, a, b) = pair_up().await;
    a.host.routes()[0].set_rate(Some(2_000_000));
    let image = png(4 * MB, 1);
    a.clip.user_copy(ClipData::png(image.clone()));
    let took = until_image(&b, &image, secs(25)).await;
    println!("4 MB at 2 Mbit/s took {took:?}");
    assert_eq!(
        (b.arrivals(), a.sees(&b).state),
        (1, DeviceState::Connected)
    );
    // The largest clip that travels with its announcement.
    let text = "x".repeat(250 << 10);
    a.copy(&text);
    b.until_clip("long text", secs(3), |c| c.as_text() == Some(&text))
        .await;
    assert_eq!(a.sees(&b).state, DeviceState::Connected);
}

#[tokio::test(start_paused = true)]
async fn an_image_moves_to_the_vpn_when_the_lan_breaks() {
    for (mode, limit) in [(Mode::Down, ms(2500)), (Mode::Dropping, secs(8))] {
        let lab = Lab::new(&["alpha", "beta"], true);
        let d = lab.all().await;
        let lan = lab.net.route("10.0.0.1", "10.0.0.2");
        let vpn = lab.net.route("100.64.0.1", "100.64.0.2");
        lan.set_rate(Some(50_000_000));
        vpn.set_rate(Some(50_000_000));
        let image = png(10 * MB, 1);
        d[0].clip.user_copy(ClipData::png(image.clone()));
        sleep(ms(500)).await;
        lan.set_mode(mode);
        let took = until_image(&d[1], &image, limit).await;
        println!("{mode:?}: arrived {took:?} later");
        sleep(secs(10)).await;
        assert_eq!(d[1].arrivals(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn an_image_copied_while_apart_catches_up() {
    let (_lab, a, b) = pair_up().await;
    let route = a.host.routes().remove(0);
    route.set_mode(Mode::Down);
    sleep(secs(1)).await;
    let image = png(2 * MB, 1);
    a.clip.user_copy(ClipData::png(image.clone()));
    sleep(secs(60)).await;
    route.set_mode(Mode::Open);
    until_image(&b, &image, secs(12)).await;
    sleep(secs(5)).await;
    assert_eq!(b.arrivals(), 1);
}
