use super::*;

/// Ends TLS on both sides with its own key and passes everything along.
async fn relay(mut from_joiner: Hosting, mut to_host: Joining) {
    let _ = tokio::io::copy_bidirectional(&mut from_joiner, &mut to_host).await;
}

#[tokio::test]
async fn a_man_in_the_middle_of_a_link_is_caught() {
    let p = Pair::new();
    let mitm = Device::new("mitm");
    // TLS refuses it when the key is pinned.
    let pinned = p.j.tls.client_pair(Some(p.h.id()));
    assert!(connect_with(pinned.clone(), &mitm, 16 << 10).await.is_err());
    assert!(connect_with(pinned, &p.h, 16 << 10).await.is_ok());

    // The joiner refuses it when the key is not.
    let (c, from_joiner) = connect(&p.j, &mitm).await;
    let (to_host, s) = connect(&mitm, &p.h).await;
    let link = p.link();
    let r = tokio::join!(
        p.host(s),
        join_with_link(c, &p.j, &link),
        relay(from_joiner, to_host)
    );
    assert_eq!(
        (r.0, r.1),
        (
            Err(PairingError::Unreachable),
            Err(PairingError::WrongDevice)
        )
    );

    // And the host refuses it even if the joiner is careless about both.
    let (c, from_joiner) = connect(&p.j, &mitm).await;
    let (to_host, s) = connect(&mitm, &p.h).await;
    let careless = PairLink {
        key: mitm.id(),
        ..link
    };
    let r = tokio::join!(
        p.host(s),
        join_with_link(c, &p.j, &careless),
        relay(from_joiner, to_host)
    );
    assert_eq!(
        (r.0, r.1),
        (Err(PairingError::Expired), Err(PairingError::Expired))
    );
    p.assert_nothing_saved();
}

#[tokio::test]
async fn a_man_in_the_middle_of_a_code_is_caught() {
    let p = Pair::new();
    let mitm = Device::new("mitm");
    let (c, from_joiner) = connect(&p.j, &mitm).await;
    let (to_host, s) = connect(&mitm, &p.h).await;
    let code = p.code();
    let r = tokio::join!(
        p.host(s),
        join_with_code(c, &p.j, &code),
        relay(from_joiner, to_host)
    );
    assert_eq!(
        (r.0, r.1),
        (Err(PairingError::WrongCode), Err(PairingError::WrongCode))
    );
    assert_eq!(p.offer.lock().unwrap().wrong_codes, 1);
    p.assert_nothing_saved();
}

#[tokio::test]
async fn a_host_that_does_not_know_the_code_is_not_saved() {
    let p = Pair::new();
    let (c, mut s) = connect(&p.j, &p.h).await;
    let fake = async {
        let channel = channel_to(&s, &p.h);
        let PairMsg::Spake(theirs) = receive(&mut s).await.unwrap() else {
            panic!()
        };
        let (state, ours) = channel.spake("111111", true);
        let key = spake_key(state, &theirs).unwrap();
        send(&mut s, PairMsg::Spake(ours)).await.unwrap();
        receive_proof(&mut s).await;
        send(&mut s, proof(channel.proof(CODE_HOST, &key)))
            .await
            .unwrap();
        // It has seen a key and a proof, and never gets a name or address.
        assert_eq!(receive(&mut s).await, Err(PairingError::Unreachable));
    };
    let (j, ()) = tokio::join!(join_with_code(c, &p.j, "222222"), fake);
    assert_eq!(j, Err(PairingError::WrongDevice));

    // Skipping straight to the end does not work either.
    let (c, mut s) = connect(&p.j, &p.h).await;
    send(&mut s, PairMsg::Info(p.h.info(&p.j))).await.unwrap();
    assert_eq!(
        join_with_code(c, &p.j, "222222").await,
        Err(PairingError::Unreachable)
    );
    p.assert_nothing_saved();
}

#[tokio::test]
async fn proofs_fail_on_another_connection() {
    let p = Pair::new();
    let code = p.code();
    // Same two devices, same keys. Only the TLS connection differs.
    let (old, _s) = connect(&p.j, &p.h).await;
    let old = channel_of(&old, &p.j);

    let (mut c, s) = connect(&p.j, &p.h).await;
    send(
        &mut c,
        proof(old.proof(QR_JOINER, &link_key(&p.link().secret))),
    )
    .await
    .unwrap();
    assert_eq!(p.host(s).await, Err(PairingError::Expired));

    // Either half of the code method from the old connection is enough to fail.
    for (spake_old, proof_old) in [(true, true), (true, false), (false, true)] {
        let (mut c, s) = connect(&p.j, &p.h).await;
        let replay = async {
            let new = channel_of(&c, &p.j);
            let spake = if spake_old { &old } else { &new };
            let key = almost_join(&mut c, spake, &code).await;
            let ours = if proof_old { &old } else { &new }.proof(CODE_JOINER, &key);
            send(&mut c, proof(ours)).await.unwrap();
        };
        tokio::join!(p.host(s), replay).0.unwrap_err();
    }
    assert_eq!(p.offer.lock().unwrap().wrong_codes, 3);
    p.assert_nothing_saved();
    p.assert_paired(p.by_link(&p.link()).await);
}

/// Changes a few bytes of a message, its length included.
fn damage(b: &mut Vec<u8>, next: &mut impl FnMut() -> usize) {
    for _ in 0..1 + next() % 3 {
        let at = next() % b.len();
        match next() % 4 {
            0 => b[at] = next() as u8,
            1 => b[at] ^= 1 << (next() % 8),
            2 => b.truncate(at.max(1)),
            _ => b.insert(at, next() as u8),
        }
    }
}

fn frame(msg: PairMsg) -> Vec<u8> {
    let mut b = BytesMut::new();
    wire::encode_into(&PairEnvelope { msg: Some(msg) }, &mut b);
    b.to_vec()
}

/// One message of an exchange is damaged by whoever sends it. Whatever comes
/// of that, nobody is saved without a right proof, nobody panics or waits
/// for ever, and the next one to join still can.
#[tokio::test(start_paused = true)]
async fn damaged_messages_never_pair_anybody() {
    let seed = getrandom::u32().unwrap();
    println!("seed {seed}");
    let mut x = u64::from(seed) | 1;
    let mut next = move || {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (x >> 33) as usize
    };
    // 0 to 2 are the joiner's messages, and 3 to 5 the host's.
    for i in 0..600 {
        let which = i % 6;
        let p = Pair::new();
        let code = p.code();
        let (mut c, mut s) = connect(&p.j, &p.h).await;
        let began = Instant::now();
        let mut intact = true;
        let mut says = |n, msg| {
            let mut b = frame(msg);
            if n == which {
                let before = b.clone();
                damage(&mut b, &mut next);
                intact = b == before;
            }
            b
        };
        async fn write(s: &mut (impl AsyncWrite + Unpin), b: Vec<u8>) {
            let _ = s.write_all(&b).await;
            let _ = s.flush().await;
        }
        let (result, saved) = if which < 3 {
            let joiner = async {
                let channel = channel_of(&c, &p.j);
                let (state, ours) = channel.spake(&code, false);
                write(&mut c, says(0, PairMsg::Spake(ours))).await;
                let Ok(PairMsg::Spake(theirs)) = receive(&mut c).await else {
                    return;
                };
                let key = spake_key(state, &theirs).unwrap();
                write(&mut c, says(1, proof(channel.proof(CODE_JOINER, &key)))).await;
                let Ok(PairMsg::Proof(_)) = receive(&mut c).await else {
                    return;
                };
                write(&mut c, says(2, PairMsg::Info(p.j.info(&p.h)))).await;
                let _ = receive(&mut c).await;
            };
            (tokio::join!(p.host(s), joiner).0, p.h.saved())
        } else {
            let host = async {
                let channel = channel_to(&s, &p.h);
                let Ok(PairMsg::Spake(theirs)) = receive(&mut s).await else {
                    return;
                };
                let (state, ours) = channel.spake(&code, true);
                let key = spake_key(state, &theirs).unwrap();
                write(&mut s, says(3, PairMsg::Spake(ours))).await;
                let Ok(PairMsg::Proof(_)) = receive(&mut s).await else {
                    return;
                };
                write(&mut s, says(4, proof(channel.proof(CODE_HOST, &key)))).await;
                let Ok(PairMsg::Info(_)) = receive(&mut s).await else {
                    return;
                };
                write(&mut s, says(5, PairMsg::Info(p.h.info(&p.j)))).await;
                let _ = receive(&mut s).await;
            };
            (
                tokio::join!(join_with_code(c, &p.j, &code), host).0,
                p.j.saved(),
            )
        };
        assert!(began.elapsed() <= JOINER_LIMIT);
        assert_eq!(result.is_ok(), saved.len() == 1);
        // Only the last message may differ, as the proofs came before it.
        if which % 3 != 2 && !intact && result.is_ok() {
            panic!("seed {seed}, {i}: paired in spite of it");
        }
        if result.is_err() {
            p.h.saved.lock().unwrap().clear();
            p.j.saved.lock().unwrap().clear();
            p.assert_paired(p.by_link(&p.link()).await);
        }
    }
}

#[tokio::test]
async fn our_own_messages_sent_back_are_refused() {
    let p = Pair::new();
    // The SPAKE2 message, as it is and relabelled as the host's.
    for relabel in [false, true] {
        let (c, mut s) = connect(&p.j, &p.h).await;
        let mirror = async {
            let PairMsg::Spake(mut spake) = receive(&mut s).await.unwrap() else {
                panic!()
            };
            if relabel {
                spake[0] = b'B';
            }
            send(&mut s, PairMsg::Spake(spake)).await.unwrap();
            if let Ok(ours @ PairMsg::Proof(_)) = receive(&mut s).await {
                send(&mut s, ours).await.unwrap();
            }
        };
        let (j, ()) = tokio::join!(join_with_code(c, &p.j, "123456"), mirror);
        let why = if relabel {
            PairingError::WrongDevice
        } else {
            PairingError::Unreachable
        };
        assert_eq!(j, Err(why));
    }
    // An honest exchange up to the last step, then the joiner's own proof.
    let (c, mut s) = connect(&p.j, &p.h).await;
    let mirror = async {
        let channel = channel_to(&s, &p.h);
        receive(&mut s).await.unwrap();
        send(&mut s, PairMsg::Spake(channel.spake("123456", true).1))
            .await
            .unwrap();
        let ours = receive_proof(&mut s).await;
        send(&mut s, PairMsg::Proof(ours)).await.unwrap();
    };
    let (j, ()) = tokio::join!(join_with_code(c, &p.j, "123456"), mirror);
    assert_eq!(j, Err(PairingError::WrongDevice));
    // The link proof.
    let (c, mut s) = connect(&p.j, &p.h).await;
    let mirror = async {
        let ours = receive_proof(&mut s).await;
        send(&mut s, PairMsg::Proof(ours)).await.unwrap();
    };
    let link = p.link();
    let (j, ()) = tokio::join!(join_with_link(c, &p.j, &link), mirror);
    assert_eq!(j, Err(PairingError::WrongDevice));
    // The host's SPAKE2 message, sent back to it as a proof.
    let (mut c, s) = connect(&p.j, &p.h).await;
    let mirror = async {
        let spake = channel_of(&c, &p.j).spake("123456", false).1;
        send(&mut c, PairMsg::Spake(spake)).await.unwrap();
        let PairMsg::Spake(theirs) = receive(&mut c).await.unwrap() else {
            panic!()
        };
        send(&mut c, PairMsg::Proof(theirs[1..].to_vec()))
            .await
            .unwrap();
    };
    assert_eq!(
        tokio::join!(p.host(s), mirror).0,
        Err(PairingError::WrongCode)
    );
    p.assert_nothing_saved();
}

#[tokio::test]
async fn bad_spake_points_are_refused() {
    let p = Pair::new();
    let code = p.code();
    let good = Channel([0; 96]).spake("123456", false).1;
    let mut identity = [0; 33];
    (identity[0], identity[1]) = (b'A', 1);
    // y = 2 is not on the curve.
    let mut off_curve = identity;
    off_curve[1] = 2;
    let host_side = [b"B", &good[1..]].concat();
    let long = [&good[..], &[0]].concat();
    for bad in [&off_curve[..], &host_side, &good[..32], &long, &[0]] {
        let (mut c, s) = connect(&p.j, &p.h).await;
        send(&mut c, PairMsg::Spake(bad.to_vec())).await.unwrap();
        assert_eq!(p.host(s).await, Err(PairingError::Unreachable));
        assert_eq!(receive(&mut c).await, fail(PairRefusal::Other));
    }
    assert_eq!(p.code(), code);
    assert_eq!(p.offer.lock().unwrap().wrong_codes, 0);

    // The identity is a real point. It leaves the host's key secret, so the
    // best the joiner can do is guess, and that counts as a try.
    let (mut c, s) = connect(&p.j, &p.h).await;
    let attack = async {
        send(&mut c, PairMsg::Spake(identity.to_vec()))
            .await
            .unwrap();
        let PairMsg::Spake(_) = receive(&mut c).await.unwrap() else {
            panic!()
        };
        let guess = channel_of(&c, &p.j).proof(CODE_JOINER, &[0; 32]);
        send(&mut c, proof(guess)).await.unwrap();
    };
    assert_eq!(
        tokio::join!(p.host(s), attack).0,
        Err(PairingError::WrongCode)
    );

    // The same from a host.
    for (first, why) in [
        (1, PairingError::WrongDevice),
        (2, PairingError::Unreachable),
    ] {
        let mut point = [0; 33];
        (point[0], point[1]) = (b'B', first);
        let (c, mut s) = connect(&p.j, &p.h).await;
        let attack = async {
            receive(&mut s).await.unwrap();
            send(&mut s, PairMsg::Spake(point.to_vec())).await.unwrap();
            if receive(&mut s).await.is_ok() {
                send(&mut s, PairMsg::Proof(vec![0; 32])).await.unwrap();
            }
        };
        let (j, ()) = tokio::join!(join_with_code(c, &p.j, "123456"), attack);
        assert_eq!(j, Err(why));
    }
    p.assert_nothing_saved();
}

#[tokio::test]
async fn garbage_and_oversized_frames_end_the_exchange() {
    let p = Pair::new();
    let frame = |body: &[u8]| [&(body.len() as u32).to_be_bytes(), body].concat();
    let encoded = |msg| {
        let mut b = BytesMut::new();
        wire::encode_into(&PairEnvelope { msg: Some(msg) }, &mut b);
        b.to_vec()
    };
    let mut bad = vec![
        frame(&[]),
        frame(&[0xff; 40]),
        u32::MAX.to_be_bytes().to_vec(),
        encoded(PairMsg::Info(p.j.info(&p.h))),
        encoded(PairMsg::Fail(PairRefusal::TooManyTries as i32)),
    ];
    for n in 0..100u32 {
        let noise = blake3::hash(&n.to_be_bytes());
        bad.push(frame(&noise.as_bytes()[..n as usize % 33]));
    }
    for bytes in &bad {
        let (mut c, s) = connect(&p.j, &p.h).await;
        let attack = async {
            c.write_all(bytes).await.unwrap();
            c.flush().await.unwrap();
            receive(&mut c).await
        };
        let (h, j) = tokio::join!(p.host(s), attack);
        assert_eq!(
            (h, j),
            (Err(PairingError::Unreachable), fail(PairRefusal::Other))
        );

        // A host that answers with it. `Fail` is the one thing that is heeded.
        let (c, mut s) = connect(&p.j, &p.h).await;
        s.write_all(bytes).await.unwrap();
        s.flush().await.unwrap();
        join_with_link(c, &p.j, &p.link()).await.unwrap_err();
    }
    p.assert_nothing_saved();
    p.assert_paired(p.by_link(&p.link()).await);
}

#[tokio::test]
async fn a_message_over_the_size_limit_is_refused_even_if_it_is_right() {
    let p = Pair::new();
    let (mut c, s) = connect(&p.j, &p.h).await;
    let long = async {
        let ours = channel_of(&c, &p.j).proof(QR_JOINER, &link_key(&p.link().secret));
        send(&mut c, proof(ours)).await.unwrap();
        receive_proof(&mut c).await;
        let name = "x".repeat(wire::MAX_PAIR_FRAME);
        let info = PairInfo {
            name,
            ..p.j.info(&p.h)
        };
        send(&mut c, PairMsg::Info(info)).await.unwrap();
    };
    assert_eq!(
        tokio::join!(p.host(s), long).0,
        Err(PairingError::Unreachable)
    );
    p.assert_nothing_saved();
    p.assert_paired(p.by_link(&p.link()).await);
}

#[tokio::test]
async fn both_ends_agree_on_the_channel_and_each_input_changes_a_proof() {
    let p = Pair::new();
    let (c, s) = connect(&p.j, &p.h).await;
    let ours = channel_of(&c, &p.j).0;
    assert_eq!(
        ours,
        Channel::new(s.get_ref().1, p.h.id(), true).unwrap().1.0
    );
    assert_eq!(
        (&ours[..32], &ours[32..64]),
        (&p.h.id().0[..], &p.j.id().0[..])
    );

    let mut seen = HashSet::new();
    for label in [QR_JOINER, QR_HOST, CODE_JOINER, CODE_HOST] {
        assert!(seen.insert(Channel(ours).proof(label, &[1; 32])));
    }
    assert!(seen.insert(Channel(ours).proof(QR_JOINER, &[2; 32])));
    // The host's key, the joiner's key, the binding.
    for at in [0, 32, 64] {
        let mut other = ours;
        other[at] ^= 1;
        assert!(seen.insert(Channel(other).proof(QR_JOINER, &[1; 32])));
    }
}
