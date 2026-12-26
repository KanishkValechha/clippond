//! The pretend "other app", and what it can be told to do.

use crate::*;
use std::{
    io::{self, BufRead, BufReader, Lines, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

/// Something for `clippond-other-app` to do. It gets one per line, as JSON, and
/// answers each with a [`Did`].
#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum Act {
    /// Clears the clipboard, and after the gap writes one item with all of this.
    Copy {
        gap_ms: u64,
        what: Vec<(String, Content)>,
    },
    CopyFiles(Vec<String>),
    /// Clears the clipboard and adds these one by one, with a pause before each.
    CopyInSteps {
        step_ms: u64,
        what: Vec<(String, Content)>,
    },
    /// Offers something and hands it over only when asked, and only after so
    /// long. None means never.
    Promise {
        names: Vec<String>,
        after_ms: Option<u64>,
        /// One more name, which turns up only then.
        mark: Option<String>,
    },
    /// Copies `flood 1`, `flood 2` and so on, and answers when it is done.
    Flood {
        every_ms: u64,
        times: u64,
    },
    /// Waits for a clip of ours and writes back its text in capitals.
    RewriteNext {
        within_ms: u64,
    },
    /// Answers once this text is there.
    AwaitText {
        text: String,
        within_ms: u64,
    },
    Contents,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum Content {
    Text(String),
    /// The same for the same seed.
    Noise {
        bytes: usize,
        seed: u64,
    },
    /// Pictures that look a little like photos.
    Tiff {
        width: usize,
        height: usize,
    },
    Png {
        width: usize,
        height: usize,
    },
}

/// Times are on a clock that all processes share.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Did {
    pub well: bool,
    pub began_ns: u64,
    pub done_ns: u64,
    pub generation: u64,
    /// Names, sizes and [`fingerprint`]s, for `Contents` only.
    pub contents: Vec<(String, usize, u64)>,
}

/// Tells contents apart without sending them around.
pub fn fingerprint(bytes: &[u8]) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

pub fn noise(bytes: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut out = Vec::with_capacity(bytes + 8);
    while out.len() < bytes {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        out.extend_from_slice(&x.to_le_bytes());
    }
    out.truncate(bytes);
    out
}

/// A running `clippond-other-app`. Its clipboard goes when this is dropped.
pub struct OtherApp {
    child: Child,
    talk: (ChildStdin, Lines<BufReader<ChildStdout>>),
    path: std::path::PathBuf,
    pub pasteboard: String,
    /// Uses the clipboard of another, who will remove it.
    guest: bool,
}

/// A name for a private clipboard that nobody else uses.
pub fn unique_name() -> String {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let n = NUMBER.fetch_add(1, Relaxed);
    format!("clippond-test-{}-{n}", std::process::id())
}

impl OtherApp {
    pub fn start(path: &Path, pasteboard: &str) -> Self {
        let (child, talk) = Self::launch(&mut Command::new(path), pasteboard);
        Self {
            child,
            talk,
            path: path.into(),
            pasteboard: pasteboard.into(),
            guest: false,
        }
    }

    /// Another app at the same clipboard.
    pub fn beside(&self) -> Self {
        let mut other = Self::start(&self.path, &self.pasteboard);
        other.guest = true;
        other
    }

    fn launch(
        c: &mut Command,
        pasteboard: &str,
    ) -> (Child, (ChildStdin, Lines<BufReader<ChildStdout>>)) {
        c.args(["--play", pasteboard]);
        let mut child = c
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap()).lines();
        (child, (input, output))
    }

    /// Starts something and doesn't wait for it.
    pub fn begin(&mut self, act: &Act) {
        let line = serde_json::to_string(act).unwrap();
        writeln!(self.talk.0, "{line}").unwrap();
    }
    pub fn finish(&mut self) -> Did {
        let line = self.talk.1.next().expect("it is running").unwrap();
        serde_json::from_str(&line).unwrap()
    }
    pub fn act(&mut self, act: Act) -> Did {
        self.begin(&act);
        let did = self.finish();
        assert!(did.well, "the other app could not {act:?}");
        did
    }

    pub fn copy(&mut self, what: &[(&str, Content)]) -> Did {
        self.copy_after(0, what)
    }
    pub fn copy_after(&mut self, gap_ms: u64, what: &[(&str, Content)]) -> Did {
        let what = what
            .iter()
            .map(|(n, c)| (n.to_string(), c.clone()))
            .collect();
        self.act(Act::Copy { gap_ms, what })
    }
    pub fn copy_text(&mut self, text: impl Into<String>) -> Did {
        self.copy(&[("public.utf8-plain-text", Content::Text(text.into()))])
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }
    /// It crashes, with its promises unkept, and is started again.
    pub fn die(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
        let (child, talk) = Self::launch(&mut Command::new(&self.path), &self.pasteboard);
        (self.child, self.talk) = (child, talk);
    }
}

impl Drop for OtherApp {
    fn drop(&mut self) {
        // It may be stuck on purpose, so somebody else has to clean up.
        let _ = self.child.kill();
        let _ = self.child.wait();
        if !self.guest {
            let _ = Command::new(&self.path)
                .args(["--release", &self.pasteboard])
                .status();
        }
    }
}

/// The other app's side of the conversation. `None` ends it.
pub fn hear(from: &mut impl Iterator<Item = io::Result<String>>) -> Option<Act> {
    serde_json::from_str(&from.next()?.ok()?).ok()
}
