use super::*;

#[test]
fn codes_cover_the_whole_range() {
    let mut first = HashSet::new();
    for _ in 0..2_000 {
        let code = random_code();
        assert!(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()));
        first.insert(code.as_bytes()[0]);
    }
    assert_eq!(first.len(), 10);
    let (a, b) = (Offer::new(0), Offer::new(0));
    assert_ne!(a.secret, b.secret);
}

fn example() -> (DeviceId, Vec<PathAddr>, String) {
    let key = DeviceId([7; 32]);
    let addrs: Vec<PathAddr> = [
        "192.168.1.4:48653",
        "[fd00::1]:48653",
        "vpn:100.64.1.2:48653",
    ]
    .map(|a| a.parse().unwrap())
    .into();
    let link = Offer::new(0).link(key, &addrs, 1_800_000_000);
    (key, addrs, link)
}

#[test]
fn links_survive_a_round_trip() {
    let (key, addrs, text) = example();
    let link: PairLink = text.parse().unwrap();
    assert_eq!(
        (link.key, &link.addrs, link.expires_unix_s),
        (key, &addrs, 1_800_000_000)
    );
    assert_eq!(link.to_string(), text);
    assert_eq!(format!(" {text}\n").parse(), Ok(link.clone()));
    assert_eq!(format!("{text}&new=thing&v2=x").parse(), Ok(link));

    let none: PairLink = Offer::new(0).link(key, &[], 0).parse().unwrap();
    assert_eq!(none.addrs, []);
    let many: PairLink = Offer::new(0)
        .link(key, &[addrs[1]; 40], u64::MAX)
        .parse()
        .unwrap();
    assert_eq!(many.addrs, [addrs[1]; MAX_ADDRS]);
}

#[test]
fn malformed_links_are_refused() {
    let (_, _, text) = example();
    let bad = |s: &str| assert_eq!(s.parse::<PairLink>(), Err(PairingError::BadLink), "{s}");
    let swap = |from: &str, to: &str| {
        assert!(text.contains(from));
        text.replacen(from, to, 1)
    };
    // Cut anywhere before the last digits.
    let end = text.find("&e=").unwrap() + 3;
    for n in 0..=end {
        bad(&text[..n]);
    }
    for name in ["v", "k", "s", "a", "e"] {
        let field = text[LINK_START.len()..]
            .split('&')
            .find(|f| f.starts_with(name))
            .unwrap();
        bad(&swap(field, "x=y"));
        bad(&format!("{text}&{field}"));
        bad(&swap(field, name));
    }
    bad(&swap("clipsync:", "https:"));
    bad(&swap("pair?", "other?"));
    bad(&swap("v=1", "v=0"));
    bad(&swap("v=1", "v=+1"));
    bad(&swap("v=1", "v="));
    bad(&swap("k=", "k=A"));
    bad(&swap("&s=", "=&s="));
    bad(&swap("&s=", "&s=AAAA"));
    bad(&swap("&s=", "&s=!"));
    bad(&swap("&a=", "&a=,"));
    bad(&swap("&a=", "&a=example.com:1,"));
    bad(&swap("&e=", "&e=+"));
    bad(&swap("&e=", "&e=99999999999999999999"));
    bad(&swap(
        "&a=",
        &format!("&a={}", "1.1.1.1:1,".repeat(MAX_ADDRS)),
    ));
    bad(&format!("{text}&x={}", "y".repeat(MAX_LINK)));
    bad(&format!("{text}&"));
}

#[test]
fn a_newer_link_asks_for_an_update() {
    let (_, _, text) = example();
    let newer = text.replace("v=1&", "v=2&");
    assert_eq!(newer.parse::<PairLink>(), Err(PairingError::NeedsUpdate));
    // Whatever else has changed in it.
    let newer = "clipsync://pair?k=other&v=3";
    assert_eq!(newer.parse::<PairLink>(), Err(PairingError::NeedsUpdate));
}

#[test]
fn debug_output_holds_no_secrets() {
    let mut offer = Offer::new(0);
    offer.code = "918273".into();
    let link: PairLink = offer.link(DeviceId([7; 32]), &[], 0).parse().unwrap();
    let out = format!("{offer:?} {link:?}");
    assert!(!out.contains("918273"));
    assert!(!out.contains(&BASE64URL_NOPAD.encode(&offer.secret)));
    assert!(!out.contains(&format!("{:?}", offer.secret)));
}
