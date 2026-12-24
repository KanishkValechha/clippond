//! Editing: the caret, the selection, undo, copying and pasting, and the mouse.

use super::{Change, Field, FieldEvent, State, one_line};
use clipsync_clipboard::{Limits, ReadError};
use gpui::{Context, MouseDownEvent, MouseMoveEvent, Pixels, Point, Window, prelude::*};
use std::{ops::Range, time::Duration};
use unicode_segmentation::UnicodeSegmentation;

/// More than any link or name has.
const LIMITS: Limits = Limits {
    max_bytes: 64 << 10,
    timeout: Duration::from_secs(2),
};

impl Field {
    pub(super) fn selected(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    pub(super) fn put_caret(
        &mut self,
        at: usize,
        keep_anchor: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.caret = at;
        if !keep_anchor {
            self.anchor = at;
        }
        self.change = None;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    /// Replaces the range, puts the caret behind the new text, and tells everyone.
    pub(super) fn replace(
        &mut self,
        range: Range<usize>,
        new: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.remember(match (range.is_empty(), new.is_empty()) {
            (true, _) => Change::Typing,
            (_, true) => Change::Deleting,
            // What an input method settles belongs to what was typed.
            _ if self.change == Some(Change::Typing) => Change::Typing,
            _ => Change::Other,
        });
        self.text.replace_range(range.clone(), new);
        self.caret = range.start + new.len();
        self.anchor = self.caret;
        window.notify_text_input_changed(&self.focus);
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    fn state(&self) -> State {
        State {
            text: self.text.clone(),
            anchor: self.anchor,
            caret: self.caret,
        }
    }

    /// Call before each change.
    pub(super) fn remember(&mut self, change: Change) {
        if change == Change::Other || self.change != Some(change) {
            self.before.push(self.state());
        }
        self.undone.clear();
        self.change = Some(change);
    }

    pub(super) fn undo(&mut self, again: bool, window: &Window, cx: &mut Context<Self>) {
        let from = if again {
            &mut self.undone
        } else {
            &mut self.before
        };
        let Some(state) = from.pop() else { return };
        let now = self.state();
        if again {
            self.before.push(now);
        } else {
            self.undone.push(now);
        }
        State {
            text: self.text,
            anchor: self.anchor,
            caret: self.caret,
        } = state;
        (self.marked, self.change) = (None, None);
        window.notify_text_input_changed(&self.focus);
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    pub(super) fn copy(&mut self, cx: &mut Context<Self>) {
        let text = self.text[self.selected()].to_string();
        let Some(by_hand) = self.by_hand.clone().filter(|_| !text.is_empty()) else {
            return;
        };
        let secret = self.secret;
        let copying = cx.background_spawn(async move { by_hand.copy(&text, secret) });
        cx.spawn(async move |me, cx| {
            if copying.await.is_err() {
                me.update(cx, |_, cx| {
                    cx.emit(FieldEvent::Failed("That couldn't be copied. Try again."));
                })
                .ok();
            }
        })
        .detach();
    }

    pub(super) fn paste(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(by_hand) = self.by_hand.clone() else {
            return;
        };
        let pasting = cx.background_spawn(async move { by_hand.paste(LIMITS) });
        self.pasting = Some(cx.spawn_in(window, async move |me, cx| {
            let pasted = pasting.await;
            me.update_in(cx, |f, window, cx| match pasted {
                Ok(text) => {
                    f.marked = None;
                    f.change = None;
                    f.replace(f.selected(), &one_line(&text), window, cx);
                    f.change = None;
                }
                Err(why) => cx.emit(FieldEvent::Failed(match why {
                    ReadError::Denied => {
                        "macOS doesn't let Clip Sync paste. Allow it in System Settings, \
                         Privacy & Security."
                    }
                    ReadError::TimedOut => {
                        "The app you copied from didn't answer. Copy it there again."
                    }
                    ReadError::TooLarge => "That is too much text to paste here.",
                    ReadError::Changed | ReadError::Gone => "There is no text to paste.",
                })),
            })
            .ok();
        }));
    }

    /// The word there, or the space or sign if there is none.
    fn word_at(&self, at: usize) -> Range<usize> {
        let mut words = self.text.split_word_bound_indices();
        let last = words.clone().next_back();
        let word = words.find(|(i, w)| at < i + w.len()).or(last);
        word.map_or(0..0, |(i, w)| i..i + w.len())
    }

    pub(super) fn before(&self, at: usize) -> usize {
        self.text[..at]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    }
    pub(super) fn after(&self, at: usize) -> usize {
        self.text[at..]
            .graphemes(true)
            .next()
            .map_or(at, |g| at + g.len())
    }
    pub(super) fn word_before(&self, at: usize) -> usize {
        self.text[..at]
            .unicode_word_indices()
            .next_back()
            .map_or(0, |(i, _)| i)
    }
    pub(super) fn word_after(&self, at: usize) -> usize {
        let next = self.text[at..].unicode_word_indices().next();
        next.map_or(self.text.len(), |(i, w)| at + i + w.len())
    }

    /// Left or right. A selection collapses to its end first.
    pub(super) fn step(&mut self, back: bool, window: &Window, cx: &mut Context<Self>) {
        let s = self.selected();
        let to = match (s.is_empty(), back) {
            (false, true) => s.start,
            (false, false) => s.end,
            (true, true) => self.before(self.caret),
            (true, false) => self.after(self.caret),
        };
        self.put_caret(to, false, window, cx);
    }

    /// Deletes the selection, or else what lies between the caret and `to`.
    pub(super) fn cut_to(&mut self, to: usize, window: &Window, cx: &mut Context<Self>) {
        let mut range = self.selected();
        if range.is_empty() {
            range = to.min(self.caret)..to.max(self.caret);
        }
        if !range.is_empty() {
            self.marked = None;
            self.replace(range, "", window, cx);
        }
    }

    pub(super) fn index_at(&self, position: Point<Pixels>) -> usize {
        match (&self.bounds, &self.line) {
            (Some(b), Some(line)) if !self.text.is_empty() => line
                .closest_index_for_x(position.x - b.left() + self.scrolled)
                .min(self.text.len()),
            _ => 0,
        }
    }

    pub(super) fn mouse_down(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.index_at(e.position);
        let whole = match e.click_count {
            0 | 1 => {
                self.dragging = true;
                return self.put_caret(at, e.modifiers.shift, window, cx);
            }
            2 => self.word_at(at),
            _ => 0..self.text.len(),
        };
        self.anchor = whole.start;
        self.put_caret(whole.end, true, window, cx);
    }

    pub(super) fn mouse_move(
        &mut self,
        e: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dragging {
            self.put_caret(self.index_at(e.position), true, window, cx);
        }
    }
}
