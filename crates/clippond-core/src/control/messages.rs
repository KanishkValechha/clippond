//! The requests and replies that travel over the socket.

use crate::api::{Command, Event, View};
use clippond_clipboard::ClipId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    /// Which build is running.
    About,
    /// The current view.
    View,
    /// The view now and each time it changes, and every event between.
    Watch,
    /// The same, with the pairing window open for as long as the connection
    /// is. A client that dies can't leave it open.
    Pair,
    /// The user started the app again, so bring up its window.
    Show,
    /// The same, because the user opened this pairing link.
    OpenLink(String),
    Do(Command),
    Fake(Fake),
}

/// Drives the pretend clipboard in tests.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fake {
    CopyText(String),
    /// Copies made-up content of this size, which passes for a PNG or is text.
    CopyNoise {
        png: bool,
        bytes: usize,
        seed: u64,
    },
    Contents,
    /// The clips written by the engine, oldest first.
    Writes,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Done,
    About(About),
    View(Box<View>),
    Event(Event),
    /// The client was too slow for this many events.
    Missed(u64),
    Contents(Contents),
    Writes(Vec<ClipId>),
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    pub version: String,
    /// Built for debugging, so how fast it is says little.
    pub debug_build: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contents {
    pub bytes: usize,
    /// The same for the same content.
    pub digest: String,
}
