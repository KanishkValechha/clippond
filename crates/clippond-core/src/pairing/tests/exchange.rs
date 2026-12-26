use super::*;

#[tokio::test]
async fn a_link_pairs_both_sides_once() {
    let p = Pair::new();
    let link = p.link();
    p.assert_paired(p.by_link(&link).await);
    assert_eq!(p.by_link(&link).await, [Err(PairingError::Expired); 2]);
    assert_eq!(p.offer.lock().unwrap().code(), None);
    assert_eq!((p.h.saved().len(), p.j.saved().len()), (1, 1));
}

#[tokio::test]
async fn a_code_pairs_both_sides_once() {
    let p = Pair::new();
    let (code, link) = (p.code(), p.link());
    p.assert_paired(
        p.by_code(&format!(" {} {}\n", &code[..3], &code[3..]))
            .await,
    );
    assert_eq!(p.by_code(&code).await, [Err(PairingError::Expired); 2]);
    assert_eq!(p.by_link(&link).await, [Err(PairingError::Expired); 2]);
    assert_eq!((p.h.saved().len(), p.j.saved().len()), (1, 1));
}

#[tokio::test]
async fn a_wrong_link_secret_is_refused_and_uses_nothing_up() {
    let p = Pair::new();
    let mut wrong = p.link();
    wrong.secret[15] ^= 1;
    for _ in 0..5 {
        assert_eq!(p.by_link(&wrong).await, [Err(PairingError::Expired); 2]);
    }
    p.assert_nothing_saved();
    p.assert_paired(p.by_link(&p.link()).await);
}

#[tokio::test]
async fn both_expire_by_the_boot_clock() {
    let p = Pair::new();
    p.advance(OFFER_MS);
    assert_eq!(p.by_link(&p.link()).await, [Err(PairingError::Expired); 2]);
    assert_eq!(p.by_code(&p.code()).await, [Err(PairingError::Expired); 2]);
    p.assert_nothing_saved();

    let p = Pair::new();
    p.advance(OFFER_MS - 1);
    p.assert_paired(p.by_code(&p.code()).await);
}

#[tokio::test]
async fn a_code_that_expires_halfway_is_refused() {
    let p = Pair::new();
    let (mut c, s) = connect(&p.j, &p.h).await;
    let joiner = async {
        let channel = channel_of(&c, &p.j);
        let key = almost_join(&mut c, &channel, &p.code()).await;
        p.advance(OFFER_MS);
        send(&mut c, proof(channel.proof(CODE_JOINER, &key)))
            .await
            .unwrap();
        receive(&mut c).await
    };
    let (h, j) = tokio::join!(p.host(s), joiner);
    assert_eq!(
        (h, j),
        (Err(PairingError::Expired), fail(PairRefusal::Expired))
    );
    p.assert_nothing_saved();
}

#[tokio::test]
async fn three_wrong_codes_cancel_the_code_but_not_the_link() {
    let p = Pair::new();
    let (code, wrong) = (p.code(), p.wrong_code());
    assert_eq!(p.by_code(&wrong).await, [Err(PairingError::WrongCode); 2]);
    assert_eq!(p.by_code(&wrong).await, [Err(PairingError::WrongCode); 2]);
    assert_eq!(p.code(), code);
    assert_eq!(
        p.by_code(&wrong).await,
        [Err(PairingError::TooManyTries); 2]
    );
    assert_eq!(p.offer.lock().unwrap().code(), None);
    assert_eq!(p.by_code(&code).await, [Err(PairingError::TooManyTries); 2]);
    p.assert_nothing_saved();
    p.assert_paired(p.by_link(&p.link()).await);
}

#[tokio::test]
async fn a_code_that_is_not_six_digits_never_leaves_the_device() {
    let p = Pair::new();
    for code in ["", "12345", "1234567", "12345a", "+12345", "١٢٣"] {
        let (c, mut s) = connect(&p.j, &p.h).await;
        assert_eq!(
            join_with_code(c, &p.j, code).await,
            Err(PairingError::WrongCode)
        );
        assert_eq!(
            receive(&mut s).await,
            Err(PairingError::Unreachable),
            "{code}"
        );
    }
}

#[tokio::test]
async fn leaving_before_the_proof_is_not_a_try_and_leaving_after_it_is() {
    let p = Pair::new();
    let code = p.code();
    for _ in 0..5 {
        let (mut c, s) = connect(&p.j, &p.h).await;
        let leave = async {
            let channel = channel_of(&c, &p.j);
            almost_join(&mut c, &channel, &code).await;
            drop(c);
        };
        assert_eq!(
            tokio::join!(p.host(s), leave).0,
            Err(PairingError::Unreachable)
        );
    }
    assert_eq!(p.code(), code);
    for _ in 0..3 {
        let (mut c, s) = connect(&p.j, &p.h).await;
        let guess = async {
            let channel = channel_of(&c, &p.j);
            almost_join(&mut c, &channel, &code).await;
            send(&mut c, PairMsg::Proof(vec![0; 32])).await.unwrap();
            drop(c);
        };
        tokio::join!(p.host(s), guess).0.unwrap_err();
    }
    assert_eq!(p.offer.lock().unwrap().code(), None);
    p.assert_nothing_saved();
}

#[tokio::test]
async fn exchanges_side_by_side_share_the_three_tries() {
    let p = Pair::new();
    let (code, offer) = (p.code(), &p.offer);
    // Four strangers get ready before any of them guesses.
    let (mut hosts, mut ready) = (Vec::new(), Vec::new());
    for _ in 0..4 {
        let (mut c, s) = connect(&p.j, &p.h).await;
        let mut h = Box::pin(p.host(s));
        let channel = channel_of(&c, &p.j);
        let key = tokio::select! {
            key = almost_join(&mut c, &channel, &code) => key,
            r = &mut h => panic!("{r:?}"),
        };
        hosts.push(h);
        ready.push((c, channel, key));
    }
    let expect = [
        PairingError::WrongCode,
        PairingError::WrongCode,
        PairingError::TooManyTries,
    ];
    for why in expect {
        let (mut c, ..) = ready.remove(0);
        send(&mut c, PairMsg::Proof(vec![0; 32])).await.unwrap();
        assert_eq!(hosts.remove(0).await, Err(why));
    }
    // The last one is right, and too late.
    let (mut c, channel, key) = ready.remove(0);
    send(&mut c, proof(channel.proof(CODE_JOINER, &key)))
        .await
        .unwrap();
    assert_eq!(hosts.remove(0).await, Err(PairingError::TooManyTries));
    assert_eq!(receive(&mut c).await, fail(PairRefusal::TooManyTries));
    assert_eq!(offer.lock().unwrap().code(), None);
    // From now on the host does not even start.
    let (mut c, s) = connect(&p.j, &p.h).await;
    let ours = channel_of(&c, &p.j).spake(&code, false).1;
    send(&mut c, PairMsg::Spake(ours)).await.unwrap();
    assert_eq!(p.host(s).await, Err(PairingError::TooManyTries));
    assert_eq!(receive(&mut c).await, fail(PairRefusal::TooManyTries));
    p.assert_nothing_saved();
}

#[tokio::test]
async fn two_joiners_at_once_add_one_device() {
    for use_link in [false, true] {
        let p = Pair::new();
        let other = Device::new("other");
        let (code, link) = (p.code(), p.link());
        let (c1, s1) = connect(&p.j, &p.h).await;
        let (c2, s2) = connect(&other, &p.h).await;
        let join = async |c, me: &Device| {
            if use_link {
                join_with_link(c, me, &link).await
            } else {
                join_with_code(c, me, &code).await
            }
        };
        let r = tokio::join!(p.host(s1), p.host(s2), join(c1, &p.j), join(c2, &other));
        assert_eq!([r.0, r.1].iter().filter(|r| r.is_ok()).count(), 1);
        assert_eq!([r.2, r.3].iter().filter(|r| r.is_ok()).count(), 1);
        assert_eq!(p.h.saved().len(), 1);
        assert_eq!(p.j.saved().len() + other.saved().len(), 1);
    }
}

#[tokio::test]
async fn using_the_link_ends_a_code_exchange_under_way() {
    let p = Pair::new();
    let (mut c, s) = connect(&p.j, &p.h).await;
    let slow = async {
        let channel = channel_of(&c, &p.j);
        let key = almost_join(&mut c, &channel, &p.code()).await;

        let other = Device::new("other");
        let (c2, s2) = connect(&other, &p.h).await;
        let link = p.link();
        let (h, j) = tokio::join!(p.host(s2), join_with_link(c2, &other, &link));
        assert_eq!((h, j), (Ok(other.id()), Ok(p.h.id())));

        send(&mut c, proof(channel.proof(CODE_JOINER, &key)))
            .await
            .unwrap();
        receive(&mut c).await
    };
    let (h, j) = tokio::join!(p.host(s), slow);
    assert_eq!(
        (h, j),
        (Err(PairingError::Expired), fail(PairRefusal::Expired))
    );
    assert_eq!(p.h.saved().len(), 1);
}

#[tokio::test]
async fn an_exchange_does_not_carry_over_to_a_new_offer() {
    for right in [true, false] {
        let p = Pair::new();
        let (mut c, s) = connect(&p.j, &p.h).await;
        let joiner = async {
            let channel = channel_of(&c, &p.j);
            let key = almost_join(&mut c, &channel, &p.code()).await;
            *p.offer.lock().unwrap() = Offer::new(p.clock.boot_ms());
            let label = if right { CODE_JOINER } else { "wrong" };
            send(&mut c, proof(channel.proof(label, &key)))
                .await
                .unwrap();
            receive(&mut c).await
        };
        let (h, j) = tokio::join!(p.host(s), joiner);
        assert_eq!(
            (h, j),
            (Err(PairingError::Expired), fail(PairRefusal::Expired))
        );
        assert_eq!(p.offer.lock().unwrap().wrong_codes, 0);
        p.assert_nothing_saved();
    }
}

#[tokio::test(start_paused = true)]
async fn strangers_who_stall_block_nobody_and_are_soon_gone() {
    let p = Pair::new();
    let began = Instant::now();
    let (code, wrong) = (p.code(), p.wrong_code());
    // One says nothing at all, one stops before its proof, one after it.
    let (_silent, s1) = connect(&p.j, &p.h).await;
    let (mut c2, s2) = connect(&p.j, &p.h).await;
    let (mut c3, s3) = connect(&p.j, &p.h).await;
    let before = async {
        let channel = channel_of(&c2, &p.j);
        almost_join(&mut c2, &channel, &wrong).await;
    };
    let after = async {
        let channel = channel_of(&c3, &p.j);
        let key = almost_join(&mut c3, &channel, &code).await;
        send(&mut c3, proof(channel.proof(CODE_JOINER, &key)))
            .await
            .unwrap();
        receive_proof(&mut c3).await;
    };
    let real = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let paired = p.by_code(&code).await;
        assert!(began.elapsed() < HOST_STEP_LIMIT);
        paired
    };
    let r = tokio::join!(p.host(s1), p.host(s2), p.host(s3), before, after, real);
    assert_eq!([r.0, r.1, r.2], [Err(PairingError::Unreachable); 3]);
    assert_eq!(began.elapsed().as_secs(), 2);
    p.assert_paired(r.5);
}

#[tokio::test]
async fn an_exchange_that_breaks_off_leaves_the_offer_as_it_was() {
    let p = Pair::new();
    let (code, link) = (p.code(), p.link());
    let (mut c, s) = connect(&p.j, &p.h).await;
    let leave = async {
        let ours = channel_of(&c, &p.j).proof(QR_JOINER, &link_key(&link.secret));
        send(&mut c, proof(ours)).await.unwrap();
        receive_proof(&mut c).await;
        drop(c);
    };
    assert_eq!(
        tokio::join!(p.host(s), leave).0,
        Err(PairingError::Unreachable)
    );
    p.assert_nothing_saved();
    assert_eq!(p.code(), code);
    p.assert_paired(p.by_link(&link).await);
}

#[tokio::test(start_paused = true)]
async fn a_joiner_gives_up_on_a_silent_host() {
    let p = Pair::new();
    for by_link in [true, false] {
        let (c, _s) = connect(&p.j, &p.h).await;
        let began = Instant::now();
        let result = if by_link {
            join_with_link(c, &p.j, &p.link()).await
        } else {
            join_with_code(c, &p.j, "123456").await
        };
        assert_eq!(result, Err(PairingError::Unreachable));
        assert_eq!(began.elapsed().as_secs(), JOINER_LIMIT.as_secs());
    }
    p.assert_nothing_saved();
}

#[tokio::test(start_paused = true)]
async fn the_host_keeps_a_device_that_never_reads_the_answer() {
    let p = Pair::new();
    let config = p.j.tls.client_pair(None);
    let (mut c, s) = connect_with(config, &p.h, 64).await.unwrap();
    let began = Instant::now();
    let joiner = async {
        let ours = channel_of(&c, &p.j).proof(QR_JOINER, &link_key(&p.link().secret));
        send(&mut c, proof(ours)).await.unwrap();
        receive_proof(&mut c).await;
        send(&mut c, PairMsg::Info(p.j.info(&p.h))).await.unwrap();
    };
    let (h, ()) = tokio::join!(p.host(s), joiner);
    assert_eq!(began.elapsed().as_secs(), HOST_STEP_LIMIT.as_secs());
    assert_eq!(h, Ok(p.j.id()));
    assert_eq!(p.h.saved().len(), 1);
}

#[tokio::test]
async fn a_full_device_says_so_and_nothing_is_saved() {
    let full = Err(PairingError::TooManyDevices);
    let p = Pair::new();
    p.h.room.store(0, Ordering::Relaxed);
    assert_eq!(p.by_link(&p.link()).await, [full; 2]);
    assert_eq!(p.by_code(&p.code()).await, [full; 2]);
    p.h.room.store(9, Ordering::Relaxed);
    // A full joiner says nothing at all, so the host only sees it leave.
    p.j.room.store(0, Ordering::Relaxed);
    assert_eq!(
        p.by_link(&p.link()).await,
        [Err(PairingError::Unreachable), full]
    );
    assert_eq!(
        p.by_code(&p.code()).await,
        [Err(PairingError::Unreachable), full]
    );
    p.assert_nothing_saved();
    p.j.room.store(9, Ordering::Relaxed);

    // The last place goes while the exchange is under way.
    let (mut c, s) = connect(&p.j, &p.h).await;
    let joiner = async {
        let ours = channel_of(&c, &p.j).proof(QR_JOINER, &link_key(&p.link().secret));
        send(&mut c, proof(ours)).await.unwrap();
        receive_proof(&mut c).await;
        p.h.room.store(0, Ordering::Relaxed);
        send(&mut c, PairMsg::Info(p.j.info(&p.h))).await.unwrap();
        receive(&mut c).await
    };
    assert_eq!(
        tokio::join!(p.host(s), joiner),
        (full, fail(PairRefusal::Full))
    );
    p.assert_nothing_saved();
}

#[tokio::test]
async fn a_device_cannot_pair_with_itself() {
    let p = Pair::new();
    let (c, s) = connect(&p.h, &p.h).await;
    let link = p.link();
    let (h, j) = tokio::join!(p.host(s), join_with_link(c, &p.h, &link));
    assert_eq!(
        (h, j),
        (Err(PairingError::ThisDevice), Err(PairingError::ThisDevice))
    );
    p.assert_nothing_saved();
}

/// Its pairing window closes as soon as it has a new device, as the command line
/// and the app do it.
struct ClosesOnSuccess<'a> {
    device: &'a Device,
    window: &'a Latch,
}

impl PairSide for ClosesOnSuccess<'_> {
    fn id(&self) -> DeviceId {
        self.device.id()
    }
    fn info_for(&self, peer: &DeviceId) -> Option<PairInfo> {
        self.device.info_for(peer)
    }
    fn commit<'a>(&'a self, peer: DeviceId, info: &'a PairInfo) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            let saved = self.device.commit(peer, info).await;
            self.window.set();
            // The disk may take a little longer.
            tokio::time::sleep(Duration::from_millis(1)).await;
            saved
        })
    }
}

#[tokio::test]
async fn a_window_that_closes_on_success_leaves_nobody_half_paired() {
    let p = Pair::new();
    let window = Latch::new();
    let side = ClosesOnSuccess {
        device: &p.h,
        window: &window,
    };
    let (c, s) = connect(&p.j, &p.h).await;
    let link = p.link();
    let (h, j) = tokio::join!(
        host_while_open(s, &side, &p.offer, &p.clock, &window),
        join_with_link(c, &p.j, &link)
    );
    p.assert_paired([h.expect("it ran to its end"), j]);
}

#[tokio::test]
async fn closing_the_window_ends_an_exchange_that_added_nobody() {
    let p = Pair::new();
    let window = Latch::new();
    let (mut c, s) = connect(&p.j, &p.h).await;
    let joiner = async {
        let channel = channel_of(&c, &p.j);
        let key = almost_join(&mut c, &channel, &p.code()).await;
        window.set();
        // Time for the host to notice.
        tokio::time::sleep(Duration::from_millis(1)).await;
        // Too late, even though it is right.
        let _ = send(&mut c, proof(channel.proof(CODE_JOINER, &key))).await;
        receive(&mut c).await
    };
    let (h, j) = tokio::join!(
        host_while_open(s, &p.h, &p.offer, &p.clock, &window),
        joiner
    );
    assert_eq!((h, j), (None, Err(PairingError::Unreachable)));
    p.assert_nothing_saved();
}

#[tokio::test]
async fn nobody_is_added_if_the_window_closes_at_that_moment() {
    // Which of two things goes first is often left to chance.
    for _ in 0..20 {
        let p = Pair::new();
        let window = Latch::new();
        let (mut c, s) = connect(&p.j, &p.h).await;
        let joiner = async {
            let channel = channel_of(&c, &p.j);
            let key = almost_join(&mut c, &channel, &p.code()).await;
            send(&mut c, proof(channel.proof(CODE_JOINER, &key)))
                .await
                .unwrap();
            receive(&mut c).await.unwrap();
            let info = p.j.info_for(&p.h.id()).unwrap();
            send(&mut c, PairMsg::Info(info)).await.unwrap();
            window.set();
            receive(&mut c).await
        };
        let (h, j) = tokio::join!(
            host_while_open(s, &p.h, &p.offer, &p.clock, &window),
            joiner
        );
        assert_eq!((h, j), (None, Err(PairingError::Unreachable)));
        p.assert_nothing_saved();
    }
}
