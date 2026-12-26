//! The options of `clippond daemon`.

use super::value;
use crate::{Failure, Outcome};
use clippond_core::{engine::Mdns, net::PathAddr};
use lexopt::Parser;
use std::{net::IpAddr, num::NonZeroU32, time::Duration};

/// The port used unless told otherwise.
pub const PORT: u16 = 48653;

const ADDRESS: &str = "ip:port, or vpn:ip:port";

#[cfg(target_os = "macos")]
const NOT_PRIVATE: &str = "--pasteboard takes a name of your own, not one of Apple's.";
#[cfg(not(target_os = "macos"))]
const NOT_PRIVATE: &str = "--pasteboard takes the full path of a Wayland socket.";

/// Only at first sight. The clipboard looks closer.
fn may_be_private(name: &str) -> bool {
    if cfg!(target_os = "macos") {
        // One of the system's would be what people copy to.
        !name.is_empty() && !name.starts_with("Apple ")
    } else {
        name.starts_with('/')
    }
}

pub struct Daemon {
    pub name: Option<String>,
    pub port: u16,
    pub bind: IpAddr,
    pub advertise: Vec<PathAddr>,
    pub peers: Vec<PathAddr>,
    pub mdns: Mdns,
    pub fake_clipboard: bool,
    /// None for the clipboard that people use. On Linux it is the path of a
    /// Wayland socket.
    pub pasteboard: Option<String>,
    pub clipboard_every: Option<Duration>,
    pub clock_skew_ms: i64,
}

impl Default for Daemon {
    fn default() -> Self {
        Self {
            name: None,
            port: PORT,
            bind: std::net::Ipv6Addr::UNSPECIFIED.into(),
            advertise: Vec::new(),
            peers: Vec::new(),
            mdns: Mdns::On,
            fake_clipboard: false,
            pasteboard: None,
            clipboard_every: None,
            clock_skew_ms: 0,
        }
    }
}

impl Daemon {
    /// Takes the option of this name, whose value may come next.
    pub(super) fn set(&mut self, option: &str, args: &mut Parser) -> Outcome {
        match option {
            "name" => self.name = Some(value(args, option, "some text")?),
            "port" => self.port = value(args, option, "a number up to 65535")?,
            "bind" => self.bind = value(args, option, "an IP address")?,
            "advertise" => self.advertise.push(value(args, option, ADDRESS)?),
            "peer" => self.peers.push(value(args, option, ADDRESS)?),
            "mdns" => {
                let what = "network, loopback or nowhere";
                self.mdns = match value::<String>(args, option, what)?.as_str() {
                    "network" => Mdns::On,
                    "loopback" => Mdns::LoopbackOnly,
                    "nowhere" => Mdns::Off,
                    _ => return Err(Failure::usage(format!("--mdns takes {what}."))),
                };
            }
            "no-mdns" => self.mdns = Mdns::Off,
            "fake-clipboard" => self.fake_clipboard = true,
            "pasteboard" => {
                let name: String = value(args, option, "a name")?;
                if !may_be_private(&name) {
                    return Err(Failure::usage(NOT_PRIVATE));
                }
                self.pasteboard = Some(name);
            }
            "clipboard-every-ms" => {
                let n: NonZeroU32 = value(args, option, "a number of milliseconds above 0")?;
                self.clipboard_every = Some(Duration::from_millis(n.get().into()));
            }
            "clock-skew-ms" => self.clock_skew_ms = value(args, option, "a whole number")?,
            _ => return Err(lexopt::Error::UnexpectedOption(format!("--{option}")).into()),
        }
        Ok(())
    }

    /// Whether the options go together.
    pub(super) fn check(&self) -> Outcome {
        if self.fake_clipboard && self.pasteboard.is_some() {
            return Err(Failure::usage(
                "--fake-clipboard and --pasteboard don't go together.",
            ));
        }
        if self.clipboard_every.is_some() && !cfg!(target_os = "macos") {
            return Err(Failure::usage(
                "--clipboard-every-ms is for macOS. Here a copy is noticed when it is made.",
            ));
        }
        // It also takes every copy for one made by hand, which would let two programs
        // that rewrite each other's clips go on for ever.
        if self.clipboard_every.is_some() && self.pasteboard.is_none() {
            return Err(Failure::usage("--clipboard-every-ms needs --pasteboard."));
        }
        Ok(())
    }
}
