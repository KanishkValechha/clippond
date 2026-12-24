//! The network between the devices, with faults on demand.

use super::{Process, Setup, programs};
use std::{
    io::{BufRead, BufReader, Lines, Write},
    process::{ChildStdin, ChildStdout, Command, Stdio},
    sync::Mutex,
};

pub struct Proxy {
    talk: Mutex<(ChildStdin, Lines<BufReader<ChildStdout>>)>,
    _process: Process,
}

impl Proxy {
    pub fn start() -> Self {
        let mut c = Command::new(programs::proxy());
        let mut p = Process::start(c.stdin(Stdio::piped()).stdout(Stdio::piped()));
        let talk = (
            p.0.stdin.take().unwrap(),
            BufReader::new(p.0.stdout.take().unwrap()).lines(),
        );
        Self {
            talk: Mutex::new(talk),
            _process: p,
        }
    }

    pub fn tell(&self, command: &str) -> String {
        let mut t = self.talk.lock().unwrap();
        writeln!(t.0, "{command}").unwrap();
        let answer = t.1.next().expect("an answer").unwrap();
        let answer = answer
            .strip_prefix("ok ")
            .unwrap_or_else(|| panic!("{command}: {answer}"));
        answer.to_string()
    }

    /// An address that leads to this port along the route.
    pub fn address(&self, route: &str, port: u16) -> String {
        format!(
            "127.0.0.1:{}",
            self.tell(&format!("open {route} 127.0.0.1:{port}"))
        )
    }

    /// A device that others can find only through these routes, `vpn` being
    /// the one that counts as a VPN.
    pub fn device(&self, name: &str, routes: &[&str]) -> Setup {
        let mut s = Setup::new(name);
        for r in routes {
            let vpn = if *r == "vpn" { "vpn:" } else { "" };
            let address = format!("{vpn}{}", self.address(r, s.port));
            s = s.with("--advertise", &address);
        }
        s
    }
}
