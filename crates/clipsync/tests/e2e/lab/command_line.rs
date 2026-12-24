//! Commands that a person would type, and what they print.

use super::{Process, binary, secs};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

/// What a finished command said.
#[derive(Debug)]
pub struct Said {
    pub code: Option<i32>,
    pub out: String,
    pub err: String,
}

/// Runs the command line with this on its standard input.
pub fn cli(profile: &Path, args: &[&str], input: &str) -> Said {
    let mut c = Command::new(binary());
    c.arg("--profile").arg(profile).args(args);
    c.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut p = Process::start(&mut c);
    // It may have ended already without reading anything.
    let _ = p.0.stdin.take().unwrap().write_all(input.as_bytes());
    let read = |mut from: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut s = String::new();
            from.read_to_string(&mut s).unwrap();
            s
        })
    };
    let out = read(Box::new(p.0.stdout.take().unwrap()));
    let err = read(Box::new(p.0.stderr.take().unwrap()));
    let code = p.wait(secs(40)).code();
    Said {
        code,
        out: out.join().unwrap(),
        err: err.join().unwrap(),
    }
}

/// A command that goes on for a while, and the lines it prints.
pub struct Running {
    pub process: Process,
    lines: mpsc::Receiver<String>,
}

impl Running {
    pub fn start(c: &mut Command) -> Self {
        let mut process = Process::start(c.stdout(Stdio::piped()).stderr(Stdio::piped()));
        let (tell, lines) = mpsc::channel();
        let out: Box<dyn Read + Send> = Box::new(process.0.stdout.take().unwrap());
        let err: Box<dyn Read + Send> = Box::new(process.0.stderr.take().unwrap());
        for from in [out, err] {
            let tell = tell.clone();
            std::thread::spawn(move || {
                let mut lines = BufReader::new(from).lines().map_while(Result::ok);
                lines.try_for_each(|l| tell.send(l))
            });
        }
        Self { process, lines }
    }
    pub fn cli(profile: &Path, command: &str) -> Self {
        Self::start(
            Command::new(binary())
                .arg("--profile")
                .arg(profile)
                .arg(command),
        )
    }
    /// The rest of the next line with this in it.
    pub fn line(&self, with: &str, limit: Duration) -> String {
        let start = Instant::now();
        loop {
            let left = limit.saturating_sub(start.elapsed());
            let line = self.lines.recv_timeout(left);
            let line = line.unwrap_or_else(|e| panic!("it never said {with:?}: {e}"));
            if let Some((_, rest)) = line.split_once(with) {
                return rest.to_string();
            }
        }
    }
    /// What it said last, and its exit code.
    pub fn end(mut self) -> (String, Option<i32>) {
        let code = self.process.wait(secs(5)).code();
        (self.lines.iter().last().unwrap_or_default(), code)
    }
}

/// `clipsync pair`, waiting for the other device.
pub struct Pairing {
    pub running: Running,
    pub link: String,
    pub code: String,
    pub address: String,
}

impl Pairing {
    pub fn open(profile: &Path) -> Self {
        let running = Running::cli(profile, "pair");
        let find = |what| running.line(what, secs(10));
        let link = format!("clipsync://{}", find("clipsync://"));
        let code = find("Or this code: ");
        let address = find("with: clipsync join ");
        Self {
            running,
            link,
            code,
            address,
        }
    }

    /// What it said last, once it has ended well.
    pub fn done(self) -> String {
        let (last, code) = self.running.end();
        assert_eq!(code, Some(0), "{last}");
        last
    }
}
