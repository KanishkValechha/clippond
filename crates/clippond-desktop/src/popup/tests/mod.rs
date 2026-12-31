//! The popup without a window: keys, what a screen reader gets, and pictures.

mod bench;
mod devices;
mod drawing;
mod firewall;
mod first_copy;
mod keyboard;
mod layout;
mod notices;
mod opened_link;
mod pairing;
mod pictures;
mod screen_reader;
mod settings;
mod typing;
mod updates;
mod views;

use super::{Backend, Page, Popup, PopupEvent, Status, keys};
use crate::{
    field,
    system::{AtLogin, FakeSystem},
    theme::{POPUP_WIDTH, Theme},
    words::{self, Direction, computer},
};
use bench::*;
use clippond_clipboard::{Access, ClipData, ClipId, Clipboard, Event, fake::FakeClipboard};
use clippond_core::{
    api::{
        self, ClipKind, Command, Delivery, Device, DeviceState, LastClip, Nearby, Notice,
        NoticeKind, PairingAttempt, PairingError, PairingOffer, RefusedBecause, Unreachable, View,
    },
    identity::DeviceId,
    net::PathClass,
};
use gpui::{
    Entity, KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent,
    TestAppContext, VisualTestContext, point, prelude::*, px, size,
};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};
use views::*;
