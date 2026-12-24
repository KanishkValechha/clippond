//! A line of text to type in: caret, selection, input methods, and what a screen
//! reader needs to follow along.
//!
//! Copying and pasting go through [`ByHand`] and not through GPUI's clipboard.
//! That one is always the real one, and an app that doesn't hand over what it
//! copied would hold up ours.

mod edit;
mod input_method;
mod render;

use clipsync_clipboard::ByHand;
use gpui::{
    App, Bounds, Context, EventEmitter, FocusHandle, Focusable, KeyBinding, Pixels, ShapedLine,
    SharedString, Task, actions, prelude::*, px,
};
use std::{ops::Range, sync::Arc};

actions!(
    field,
    [
        Backspace,
        Delete,
        DeleteWord,
        DeleteNextWord,
        DeleteToStart,
        DeleteToEnd,
        Left,
        Right,
        WordLeft,
        WordRight,
        Start,
        End,
        SelectLeft,
        SelectRight,
        SelectWordLeft,
        SelectWordRight,
        SelectStart,
        SelectEnd,
        SelectAll,
        Undo,
        Redo,
        Copy,
        Cut,
        Paste,
        Submit
    ]
);

pub fn keys() -> Vec<KeyBinding> {
    let on = Some("Field");
    vec![
        KeyBinding::new("backspace", Backspace, on),
        KeyBinding::new("delete", Delete, on),
        KeyBinding::new("alt-backspace", DeleteWord, on),
        KeyBinding::new("alt-delete", DeleteNextWord, on),
        KeyBinding::new("cmd-backspace", DeleteToStart, on),
        KeyBinding::new("ctrl-k", DeleteToEnd, on),
        KeyBinding::new("left", Left, on),
        KeyBinding::new("right", Right, on),
        KeyBinding::new("alt-left", WordLeft, on),
        KeyBinding::new("alt-right", WordRight, on),
        KeyBinding::new("cmd-left", Start, on),
        KeyBinding::new("home", Start, on),
        KeyBinding::new("ctrl-a", Start, on),
        KeyBinding::new("cmd-right", End, on),
        KeyBinding::new("end", End, on),
        KeyBinding::new("ctrl-e", End, on),
        KeyBinding::new("shift-left", SelectLeft, on),
        KeyBinding::new("shift-right", SelectRight, on),
        KeyBinding::new("alt-shift-left", SelectWordLeft, on),
        KeyBinding::new("alt-shift-right", SelectWordRight, on),
        KeyBinding::new("cmd-shift-left", SelectStart, on),
        KeyBinding::new("cmd-shift-right", SelectEnd, on),
        KeyBinding::new("cmd-a", SelectAll, on),
        KeyBinding::new("cmd-z", Undo, on),
        KeyBinding::new("cmd-shift-z", Redo, on),
        KeyBinding::new("cmd-c", Copy, on),
        KeyBinding::new("cmd-x", Cut, on),
        KeyBinding::new("cmd-v", Paste, on),
        KeyBinding::new("enter", Submit, on),
    ]
}

pub enum FieldEvent {
    Changed,
    Submitted,
    /// Copying or pasting didn't work, for this reason.
    Failed(&'static str),
}

/// The text with its caret, as it was.
#[derive(Clone)]
struct State {
    text: String,
    anchor: usize,
    caret: usize,
}

/// Changes of one kind in a row are undone together.
#[derive(Clone, Copy, PartialEq)]
enum Change {
    Typing,
    Deleting,
    Other,
}

pub struct Field {
    id: &'static str,
    label: SharedString,
    placeholder: SharedString,
    focus: FocusHandle,
    /// What is copied from here is marked, so that it stays on this Mac.
    secret: bool,
    by_hand: Option<Arc<dyn ByHand>>,
    /// Dropping it forgets a paste that hasn't arrived yet.
    pasting: Option<Task<()>>,
    text: String,
    /// Where the selection began, and where the caret is.
    anchor: usize,
    caret: usize,
    /// What an input method has not settled yet.
    marked: Option<Range<usize>>,
    before: Vec<State>,
    undone: Vec<State>,
    /// The change under way. Moving the caret ends it.
    change: Option<Change>,
    line: Option<ShapedLine>,
    bounds: Option<Bounds<Pixels>>,
    /// How far a long text has moved to the left.
    scrolled: Pixels,
    dragging: bool,
}

impl EventEmitter<FieldEvent> for Field {}

impl Focusable for Field {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Field {
    pub fn new(
        id: &'static str,
        label: &'static str,
        placeholder: &'static str,
        secret: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            id,
            label: label.into(),
            placeholder: placeholder.into(),
            focus: cx.focus_handle().tab_stop(true),
            secret,
            by_hand: None,
            pasting: None,
            text: String::new(),
            anchor: 0,
            caret: 0,
            marked: None,
            before: Vec::new(),
            undone: Vec::new(),
            change: None,
            line: None,
            bounds: None,
            scrolled: px(0.),
            dragging: false,
        }
    }

    pub fn use_clipboard(&mut self, by_hand: Arc<dyn ByHand>) {
        self.by_hand = Some(by_hand);
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.remember(Change::Other);
        self.text = one_line(text);
        (self.caret, self.anchor, self.marked) = (self.text.len(), self.text.len(), None);
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    /// Shows something else, without an event, as nobody typed it.
    pub fn show(&mut self, text: &str, cx: &mut Context<Self>) {
        self.clear(cx);
        self.text = one_line(text);
        (self.caret, self.anchor) = (self.text.len(), self.text.len());
    }

    /// Without an event, as nobody typed that. And for good, as what was in it may
    /// be a secret.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.text.clear();
        self.before.clear();
        self.undone.clear();
        self.pasting = None;
        (self.caret, self.anchor, self.marked) = (0, 0, None);
        cx.notify();
    }
}

/// A link from a chat may come with line breaks around it.
fn one_line(text: &str) -> String {
    text.trim_matches(['\r', '\n']).replace(['\r', '\n'], " ")
}
