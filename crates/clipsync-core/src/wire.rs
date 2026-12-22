//! Messages between devices. Each frame is a 4-byte length and then a Protocol
//! Buffers message. Unknown fields are ignored, so older apps survive small
//! additions.

use bytes::{BufMut, Bytes, BytesMut};
use prost::{
    DecodeError, Message,
    encoding::{DecodeContext, WireType, decode_key, decode_varint, skip_field},
};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt};

/// Raised when a small addition ships. The major version is in the TLS ALPN.
pub const MINOR: u32 = 0;
pub const MAX_PAIR_FRAME: usize = 4 << 10;
/// Clips up to this size travel inside the `Clip` message.
pub const INLINE_MAX: u64 = 256 << 10;
/// Clips up to this size are pushed without being asked for.
pub const PUSH_MAX: u64 = 10 << 20;
pub const CLIP_MAX: u64 = 50 << 20;
pub const CHUNK: usize = 128 << 10;
/// The largest message is a clip with its content inside, plus a few fields.
pub const MAX_FRAME: usize = INLINE_MAX as usize + (8 << 10);
/// More than any device sends. An entry can be 2 bytes here and over 100 in
/// memory, so they are counted before anything is decoded.
const MAX_ENTRIES: usize = 1024;

#[derive(Clone, PartialEq, Message)]
pub struct Envelope {
    #[prost(oneof = "Msg", tags = "1, 2, 3, 4, 5, 6, 7, 8, 9, 10")]
    pub msg: Option<Msg>,
}

/// The field that holds [`Members`] in an [`Envelope`].
const MEMBERS: u32 = 8;

#[derive(Clone, PartialEq, prost::Oneof)]
pub enum Msg {
    #[prost(message, tag = "1")]
    Hello(Hello),
    #[prost(message, tag = "2")]
    Clip(Clip),
    #[prost(message, tag = "3")]
    Want(Want),
    #[prost(message, tag = "4")]
    Chunk(Chunk),
    #[prost(message, tag = "5")]
    Ack(Ack),
    #[prost(message, tag = "6")]
    Ping(Ping),
    #[prost(message, tag = "7")]
    Pong(Ping),
    #[prost(message, tag = "8")]
    Members(Members),
    #[prost(message, tag = "9")]
    Goodbye(Goodbye),
    #[prost(message, tag = "10")]
    Status(Status),
}

#[derive(Clone, PartialEq, Message)]
pub struct Hello {
    #[prost(uint32, tag = "1")]
    pub minor: u32,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(string, tag = "3")]
    pub platform: String,
    #[prost(string, repeated, tag = "4")]
    pub features: Vec<String>,
    #[prost(string, repeated, tag = "5")]
    pub addrs: Vec<String>,
    /// The random name this device uses on mDNS.
    #[prost(string, tag = "6")]
    pub discovery_id: String,
    /// True for the second connection, which carries only large clips.
    #[prost(bool, tag = "7")]
    pub bulk: bool,
    #[prost(bool, tag = "8")]
    pub paused: bool,
    #[prost(message, optional, tag = "9")]
    pub clip: Option<ClipState>,
    #[prost(uint64, tag = "10")]
    pub clock_ms: u64,
    /// Random per launch, so a peer that restarted is noticed at once.
    #[prost(uint64, tag = "11")]
    pub session: u64,
    /// The dialler reached us through a VPN address. The other side can't
    /// always tell, and both must agree which connections are duplicates.
    #[prost(bool, tag = "12")]
    pub vpn: bool,
}

/// What a device holds, and whether it shares at all. Without an ID it holds
/// nothing.
#[derive(Clone, PartialEq, Message)]
pub struct ClipState {
    #[prost(bytes = "vec", tag = "1")]
    pub id: Vec<u8>,
    #[prost(uint64, tag = "2")]
    pub age_ms: u64,
    /// Something was copied that will not be shared, such as a password.
    #[prost(bool, tag = "3")]
    pub private: bool,
    #[prost(uint64, tag = "4")]
    pub stamp_ms: u64,
    #[prost(uint32, tag = "5")]
    pub stamp_counter: u32,
    #[prost(bool, tag = "6")]
    pub paused: bool,
    /// It doesn't know yet what is on its clipboard, and says so when it does.
    /// Until then it can take nothing.
    #[prost(bool, tag = "7")]
    pub looking: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct Clip {
    #[prost(bytes = "vec", tag = "1")]
    pub id: Vec<u8>,
    #[prost(bytes = "vec", tag = "2")]
    pub origin: Vec<u8>,
    #[prost(uint64, tag = "3")]
    pub stamp_ms: u64,
    #[prost(uint32, tag = "4")]
    pub stamp_counter: u32,
    #[prost(uint64, tag = "5")]
    pub age_ms: u64,
    #[prost(bytes = "vec", tag = "6")]
    pub hash: Vec<u8>,
    #[prost(message, repeated, tag = "7")]
    pub parts: Vec<Part>,
    /// Every part back to back, when small enough. Otherwise chunks follow on
    /// the bulk connection.
    #[prost(bytes = "bytes", optional, tag = "8")]
    pub inline: Option<Bytes>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Part {
    /// 1 text, 2 HTML, 3 RTF, 4 PNG.
    #[prost(uint32, tag = "1")]
    pub format: u32,
    #[prost(uint64, tag = "2")]
    pub size: u64,
}

#[derive(Clone, PartialEq, Message)]
pub struct Want {
    /// Empty means "whatever you have now".
    #[prost(bytes = "vec", tag = "1")]
    pub id: Vec<u8>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Chunk {
    #[prost(uint64, tag = "1")]
    pub offset: u64,
    #[prost(bytes = "bytes", tag = "2")]
    pub data: Bytes,
}

#[derive(Clone, PartialEq, Message)]
pub struct Ack {
    #[prost(bytes = "vec", tag = "1")]
    pub id: Vec<u8>,
    #[prost(enumeration = "AckKind", tag = "2")]
    pub kind: i32,
    #[prost(enumeration = "Refusal", tag = "3")]
    pub refusal: i32,
    /// The stamp it came with. The same clip may be on its way with a later one,
    /// which a refusal says nothing about.
    #[prost(uint64, tag = "4")]
    pub stamp_ms: u64,
    #[prost(uint32, tag = "5")]
    pub stamp_counter: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, prost::Enumeration)]
#[repr(i32)]
pub enum AckKind {
    Unknown = 0,
    /// All the content is here and the hash matches.
    Received = 1,
    /// It is on the system clipboard.
    Applied = 2,
    Refused = 3,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, prost::Enumeration)]
#[repr(i32)]
pub enum Refusal {
    None = 0,
    /// The peer already has something newer.
    Older = 1,
    Paused = 2,
    TooLarge = 3,
    Stale = 4,
    Damaged = 5,
    Clipboard = 6,
}

#[derive(Clone, PartialEq, Message)]
pub struct Ping {
    #[prost(uint64, tag = "1")]
    pub nonce: u64,
    /// The time by the sender's idea of the shared clock.
    #[prost(uint64, tag = "2")]
    pub clock_ms: u64,
    /// What the sender holds. Missing on the connection for large clips.
    #[prost(message, optional, tag = "3")]
    pub clip: Option<ClipState>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Members {
    #[prost(message, repeated, tag = "1")]
    pub list: Vec<Member>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Member {
    #[prost(bytes = "vec", tag = "1")]
    pub id: Vec<u8>,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(string, tag = "3")]
    pub platform: String,
    #[prost(string, repeated, tag = "4")]
    pub addrs: Vec<String>,
    #[prost(string, tag = "5")]
    pub discovery_id: String,
    /// Goes up each time the device is paired by hand. Removal beats adding
    /// at the same epoch, so an introduction can't undo a removal.
    #[prost(uint64, tag = "6")]
    pub epoch: u64,
    #[prost(bool, tag = "7")]
    pub removed: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct Goodbye {
    #[prost(enumeration = "Leaving", tag = "1")]
    pub reason: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, prost::Enumeration)]
#[repr(i32)]
pub enum Leaving {
    Unknown = 0,
    Sleeping = 1,
    Quitting = 2,
    /// Another connection does this one's job.
    Duplicate = 3,
    Removed = 4,
}

#[derive(Clone, PartialEq, Message)]
pub struct Status {
    #[prost(bool, tag = "1")]
    pub paused: bool,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(string, repeated, tag = "3")]
    pub addrs: Vec<String>,
}

// Pairing has its own, smaller, set of messages.

#[derive(Clone, PartialEq, Message)]
pub struct PairEnvelope {
    #[prost(oneof = "PairMsg", tags = "1, 2, 3, 4")]
    pub msg: Option<PairMsg>,
}

/// `pairing.rs` shows the order they come in.
#[derive(Clone, PartialEq, prost::Oneof)]
pub enum PairMsg {
    /// One side's half of SPAKE2, when a code was typed.
    #[prost(bytes = "vec", tag = "1")]
    Spake(Vec<u8>),
    /// Proof of knowing the link's secret or the code.
    #[prost(bytes = "vec", tag = "2")]
    Proof(Vec<u8>),
    /// Sent only to a device that has proved itself.
    #[prost(message, tag = "3")]
    Info(PairInfo),
    #[prost(enumeration = "PairRefusal", tag = "4")]
    Fail(i32),
}

#[derive(Clone, PartialEq, Message)]
pub struct PairInfo {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(string, tag = "2")]
    pub platform: String,
    #[prost(string, repeated, tag = "3")]
    pub addrs: Vec<String>,
    #[prost(string, tag = "4")]
    pub discovery_id: String,
    /// The lowest epoch the sender would accept for the receiver.
    #[prost(uint64, tag = "5")]
    pub your_epoch: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, prost::Enumeration)]
#[repr(i32)]
pub enum PairRefusal {
    Other = 0,
    WrongCode = 1,
    Expired = 2,
    TooManyTries = 3,
    /// It has as many devices as it can hold.
    Full = 4,
}

pub fn encode_into<M: Message>(m: &M, out: &mut BytesMut) {
    let len = m.encoded_len();
    out.reserve(len + 4);
    out.put_u32(len as u32);
    m.encode(out).expect("room was reserved");
}

pub fn encode(msg: Msg) -> BytesMut {
    let mut b = BytesMut::new();
    encode_into(&Envelope { msg: Some(msg) }, &mut b);
    b
}

/// Reads one frame, checking its size before setting any memory aside.
pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R, max: usize) -> io::Result<Bytes> {
    let len = r.read_u32().await? as usize;
    if len > max {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame too large",
        ));
    }
    let mut buf = BytesMut::with_capacity(len);
    let mut left = r.take(len as u64);
    while buf.len() < len {
        if left.read_buf(&mut buf).await? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
    }
    Ok(buf.freeze())
}

/// `Ok(None)` is a message from a newer version that this one does not know.
pub fn decode(frame: Bytes) -> io::Result<Option<Msg>> {
    let bad = |e| io::Error::new(io::ErrorKind::InvalidData, e);
    if entries(&frame).map_err(bad)? > MAX_ENTRIES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "too many devices",
        ));
    }
    Envelope::decode(frame).map(|e| e.msg).map_err(bad)
}

/// How many device entries a message holds. A message may repeat its device
/// list, and the decoder joins them, so this adds them up.
fn entries(mut frame: &[u8]) -> Result<usize, DecodeError> {
    let mut n = 0;
    while !frame.is_empty() {
        let (field, kind) = decode_key(&mut frame)?;
        if (field, kind) == (MEMBERS, WireType::LengthDelimited) {
            let len = decode_varint(&mut frame)?;
            let len = usize::try_from(len).unwrap_or(usize::MAX).min(frame.len());
            let (mut list, rest) = frame.split_at(len);
            frame = rest;
            while !list.is_empty() {
                let (field, kind) = decode_key(&mut list)?;
                skip_field(kind, field, &mut list, DecodeContext::default())?;
                n += 1;
            }
        } else {
            skip_field(kind, field, &mut frame, DecodeContext::default())?;
        }
    }
    Ok(n)
}

/// Names come from other devices. Whatever arrives, the result is one short
/// line with something to see in it.
pub fn clean_name(s: &str) -> String {
    // Languages need three at most. More of them cover the lines around.
    let mut marks = 0;
    let few_marks = |c: &char| {
        if is_mark(*c) {
            marks += 1;
        } else if !joins(*c) {
            marks = 0;
        }
        !is_mark(*c) || marks <= 3
    };
    let s: String = trim_unseen(&one_line(s))
        .chars()
        .filter(few_marks)
        .take(60)
        .collect();
    let s = trim_unseen(&s);
    if s.is_empty() {
        "Unnamed device".into()
    } else {
        s.into()
    }
}

/// `s` as one line, without anything that can't be seen or that changes how the
/// text around it looks.
pub fn one_line(s: &str) -> String {
    let seen: String = s
        .chars()
        .filter(|c| c.is_whitespace() || !is_hidden(*c))
        .collect();
    seen.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Characters that only do something between or after others.
fn trim_unseen(s: &str) -> &str {
    let unseen = |c| c == ' ' || joins(c);
    s.trim_start_matches(|c| unseen(c) || is_mark(c))
        .trim_end_matches(unseen)
}

fn joins(c: char) -> bool {
    matches!(c, '\u{200c}' | '\u{200d}' | '\u{fe0f}')
}

/// Whether it goes above, below or around the letter before it.
fn is_mark(c: char) -> bool {
    use unicode_properties::{GeneralCategory as Is, UnicodeGeneralCategory};
    !joins(c) && matches!(c.general_category(), Is::NonspacingMark | Is::EnclosingMark)
}

/// Characters that show nothing, or change how the text around them is laid
/// out. From Unicode's Default_Ignorable_Code_Point, plus format controls and
/// a few blanks. The joiners that emoji and some scripts need are allowed.
fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}' | '\u{200e}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}'
            | '\u{fe00}'..='\u{fe0e}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
            | '\u{13430}'..='\u{1345f}' | '\u{16fe4}' | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d159}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

#[cfg(test)]
mod tests {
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
}
