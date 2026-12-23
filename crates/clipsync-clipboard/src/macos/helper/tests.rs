use super::presence::is_locked_or_hidden;
use super::*;
use crate::*;
use objc2_app_kit::NSPasteboardAccessBehavior;
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString};

/// Reading in any other state would bring up the system's question.
#[test]
fn only_always_allow_allows() {
    use NSPasteboardAccessBehavior as Setting;
    assert_eq!(access_of(Setting::AlwaysAllow), Access::Allowed);
    assert_eq!(access_of(Setting::AlwaysDeny), Access::Denied);
    assert_eq!(access_of(Setting::Ask), Access::NeedsUser);
    assert_eq!(access_of(Setting::Default), Access::NeedsUser);
    assert_eq!(access_of(Setting(99)), Access::NeedsUser);
}

#[test]
fn a_locked_or_hidden_session_has_nobody() {
    let hidden = |all: &[(&'static str, bool)]| {
        let keys: Vec<_> = all
            .iter()
            .map(|(k, _)| CFString::from_static_str(k))
            .collect();
        let keys: Vec<&CFString> = keys.iter().map(|k| &**k).collect();
        let values: Vec<_> = all.iter().map(|(_, v)| CFBoolean::new(*v)).collect();
        is_locked_or_hidden(CFDictionary::from_slices(&keys, &values).as_opaque())
    };
    let (locked, in_front) = ("CGSSessionScreenIsLocked", "kCGSSessionOnConsoleKey");
    assert!(!hidden(&[(in_front, true)]));
    assert!(!hidden(&[(in_front, true), (locked, false)]));
    assert!(hidden(&[(in_front, true), (locked, true)]));
    assert!(hidden(&[(in_front, false)]));
    assert!(!hidden(&[]));
}
