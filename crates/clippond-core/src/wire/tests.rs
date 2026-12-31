use super::*;

#[test]
fn a_name_is_one_line_with_something_in_it() {
    for (dirty, clean) in [
        (
            "Kanishk\u{2019}s MacBook Pro",
            "Kanishk\u{2019}s MacBook Pro",
        ),
        ("  two\nlines\r\n\tand a tab ", "two lines and a tab"),
        ("a\u{2028}b\u{2029}c\u{85}d\u{b}e", "a b c d e"),
        ("wide     gap\u{3000}\u{a0}\u{2003}here", "wide gap here"),
        ("safe\u{202e}cod.exe\u{61c}\u{2066}\u{200f}", "safecod.exe"),
        ("\u{1b}[31mred\u{0}", "[31mred"),
        ("Pixel\u{e0041}\u{feff}\u{ad}", "Pixel"),
        // Real names that need marks or joiners.
        ("Rene\u{301}'s", "Rene\u{301}'s"),
        (
            "\u{1f469}\u{200d}\u{1f4bb} laptop",
            "\u{1f469}\u{200d}\u{1f4bb} laptop",
        ),
        (
            "\u{915}\u{94d}\u{200d}\u{937}",
            "\u{915}\u{94d}\u{200d}\u{937}",
        ),
        ("\u{301}\u{200d}x", "x"),
        // Vietnamese, pointed Hebrew and Thai as they are written.
        ("Vie\u{323}\u{302}t", "Vie\u{323}\u{302}t"),
        (
            "\u{5e9}\u{5bc}\u{5c1}\u{5b8}",
            "\u{5e9}\u{5bc}\u{5c1}\u{5b8}",
        ),
        ("\u{e17}\u{e35}\u{e48}", "\u{e17}\u{e35}\u{e48}"),
        // Piled up, also with something unseen in between.
        (
            "Z\u{301}\u{302}\u{303}\u{304}\u{305}a\u{301}",
            "Z\u{301}\u{302}\u{303}a\u{301}",
        ),
        (
            "Z\u{489}\u{489}\u{200d}\u{489}\u{fe0f}\u{e47}x",
            "Z\u{489}\u{489}\u{200d}\u{489}\u{fe0f}x",
        ),
    ] {
        assert_eq!(clean_name(dirty), clean, "{dirty:?}");
    }
    let unseen = [
        "",
        " ",
        "\n\t",
        "\u{200b}",
        "\u{3164}",
        "\u{2028}",
        "\u{61c}",
        "\u{115f}\u{1160}",
        "\u{ffa0}",
        "\u{2800}",
        "\u{feff}",
        "\u{ad}",
        "\u{34f}",
        "\u{180e}",
        "\u{2060}",
        "\u{2065}",
        "\u{200d}",
        "\u{200c} \u{fe0f}",
        "\u{fe0e}",
        "\u{e0020}",
        "\u{e01ef}",
        "\u{1d159}",
        "\u{1d173}",
        "\u{202e} \u{202c}",
        "\u{301}\u{302}",
        "\u{17b4}",
        "\u{fffa}",
        "\u{13430}",
        "\u{1bca0}",
        "\u{16fe4}",
        "\u{180b}",
        "\u{85}",
        "\u{7f}",
    ];
    for name in unseen {
        assert_eq!(clean_name(name), "Unnamed device", "{name:?}");
    }
}

#[test]
fn a_long_name_is_cut_without_loose_ends() {
    assert_eq!(clean_name(&"x".repeat(500)).len(), 60);
    // What can't be seen does not use up the length, or hide the rest.
    let hidden = format!("{}name", "\u{200b} ".repeat(500));
    assert_eq!(clean_name(&hidden), "name");
    let cut = format!("{} {}", "x".repeat(59), "y");
    assert_eq!(clean_name(&cut), "x".repeat(59));
}

#[test]
fn a_flood_of_devices_is_refused_before_it_is_decoded() {
    let empty = |n| wire_members(n).freeze().split_off(4);
    fn wire_members(n: usize) -> BytesMut {
        encode(Msg::Members(Members {
            list: vec![Member::default(); n],
        }))
    }
    assert!(
        matches!(decode(empty(MAX_ENTRIES)), Ok(Some(Msg::Members(m))) if m.list.len() == MAX_ENTRIES)
    );
    assert!(decode(empty(MAX_ENTRIES + 1)).is_err());
    // Spread over repeats of the field, which the decoder joins.
    let halves = [empty(MAX_ENTRIES / 2 + 1), empty(MAX_ENTRIES / 2 + 1)].concat();
    assert!(decode(halves.into()).is_err());
    // Behind another message, and with its last entry cut off.
    let ping = encode(Msg::Ping(Ping {
        nonce: 1,
        clock_ms: 1,
        clip: None,
    }))
    .freeze()
    .split_off(4);
    assert!(decode([ping, empty(MAX_ENTRIES + 1)].concat().into()).is_err());
    assert!(decode(empty(5).split_to(7)).is_err());
}

/// What 0.1.0 and 0.1.1 know of a greeting, as far as it matters.
#[derive(Clone, PartialEq, Message)]
struct OldHello {
    #[prost(string, tag = "2")]
    name: String,
    #[prost(uint64, tag = "11")]
    session: u64,
    #[prost(bool, tag = "12")]
    vpn: bool,
}

#[test]
fn versions_that_say_none_and_those_that_do_understand_each_other() {
    let new = Hello {
        name: "alpha".into(),
        session: 7,
        vpn: true,
        version: "0.1.2".into(),
        ..Default::default()
    };
    let old = OldHello::decode(new.encode_to_vec().as_slice()).unwrap();
    assert_eq!(
        (old.name.as_str(), old.session, old.vpn),
        ("alpha", 7, true)
    );
    let new = Hello::decode(old.encode_to_vec().as_slice()).unwrap();
    assert_eq!((new.name.as_str(), new.version.as_str()), ("alpha", ""));
}

#[test]
fn a_version_is_nothing_but_numbers() {
    assert_eq!(clean_version("0.1.2").as_deref(), Some("0.1.2"));
    let long = "1".repeat(21);
    for wrong in ["", "0.1.2 is a virus", "<b>1</b>", "٣", "1\n2", &long] {
        assert_eq!(clean_version(wrong), None, "{wrong:?}");
    }
}

#[test]
fn a_whole_inline_clip_fits_in_a_frame() {
    let clip = Clip {
        id: vec![0xff; 16],
        origin: vec![0xff; 32],
        stamp_ms: u64::MAX,
        stamp_counter: u32::MAX,
        age_ms: u64::MAX,
        hash: vec![0xff; 32],
        parts: vec![
            Part {
                format: u32::MAX,
                size: u64::MAX
            };
            4
        ],
        inline: Some(vec![0; INLINE_MAX as usize].into()),
    };
    assert!(encode(Msg::Clip(clip)).len() <= MAX_FRAME);
    let chunk = Chunk {
        offset: u64::MAX,
        data: vec![0; CHUNK].into(),
    };
    assert!(encode(Msg::Chunk(chunk)).len() <= MAX_FRAME);
}
