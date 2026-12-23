//! What tests may do to the pretend clipboard.

use super::messages::{Contents, Fake, Reply};
use bytes::Bytes;
use clipsync_clipboard::{ClipData, fake::FakeClipboard};

pub(super) fn fake(f: Fake, clipboard: &FakeClipboard) -> Reply {
    let copy = |data: ClipData| {
        let c = contents(&data);
        clipboard.user_copy(data);
        Reply::Contents(c)
    };
    match f {
        Fake::CopyText(text) => copy(ClipData::text(text)),
        Fake::CopyNoise { bytes, .. } if bytes > 64 << 20 => {
            Reply::Error("That is more than 64 MB.".into())
        }
        Fake::CopyNoise {
            png: true,
            bytes,
            seed,
        } => copy(ClipData::png(png(bytes, seed))),
        Fake::CopyNoise {
            png: false,
            bytes,
            seed,
        } => {
            let text: String = noise(bytes, seed)
                .iter()
                .map(|b| char::from(b'a' + b % 26))
                .collect();
            copy(ClipData::text(text))
        }
        Fake::Contents => Reply::Contents(contents(&clipboard.contents())),
        Fake::Writes => Reply::Writes(clipboard.writes().into_iter().map(|(id, _)| id).collect()),
    }
}

fn contents(data: &ClipData) -> Contents {
    let mut hash = blake3::Hasher::new();
    for (format, bytes) in &data.parts {
        hash.update(&[*format as u8])
            .update(&(bytes.len() as u64).to_le_bytes())
            .update(bytes);
    }
    Contents {
        bytes: data.len(),
        digest: hash.finalize().to_hex().to_string(),
    }
}

fn noise(bytes: usize, seed: u64) -> Vec<u8> {
    let mut out = vec![0; bytes];
    blake3::Hasher::new()
        .update(&seed.to_le_bytes())
        .finalize_xof()
        .fill(&mut out);
    out
}

/// Just enough of a header for its size to be read.
fn png(bytes: usize, seed: u64) -> Bytes {
    let mut out = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x04\0\0\0\x03\0".to_vec();
    out.extend(noise(bytes.saturating_sub(out.len()), seed));
    out.into()
}
