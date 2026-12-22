//! A line of text to type in: caret, selection, input methods, and what a screen
//! reader needs to follow along.
//!
//! Copying and pasting go through [`ByHand`] and not through GPUI's clipboard.
//! That one is always the real one, and an app that doesn't hand over what it
//! copied would hold up ours.

use crate::theme::*;
use clipsync_clipboard::{ByHand, Limits, ReadError};
use gpui::{
    AccessibleAction, App, Bounds, Context, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, InspectorElementId,
    KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Role,
    ShapedLine, SharedString, Style, Task, TextRun, UTF16Selection, UnderlineStyle, Window,
    accesskit, actions, div, fill, point, prelude::*, px, relative, size,
};
use std::{ops::Range, sync::Arc, time::Duration};
use unicode_segmentation::UnicodeSegmentation;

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

/// More than any link or name has.
const LIMITS: Limits = Limits {
    max_bytes: 64 << 10,
    timeout: Duration::from_secs(2),
};

pub enum FieldEvent {
    Changed,
    Submitted,
    /// Copying or pasting didn't work, for this reason.
    Trouble(&'static str),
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

    fn selected(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    fn put_caret(&mut self, at: usize, keep_anchor: bool, window: &Window, cx: &mut Context<Self>) {
        self.caret = at;
        if !keep_anchor {
            self.anchor = at;
        }
        self.change = None;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    /// Replaces the range, puts the caret behind the new text, and tells everyone.
    fn replace(&mut self, range: Range<usize>, new: &str, window: &Window, cx: &mut Context<Self>) {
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
    fn remember(&mut self, change: Change) {
        if change == Change::Other || self.change != Some(change) {
            self.before.push(self.state());
        }
        self.undone.clear();
        self.change = Some(change);
    }

    fn undo(&mut self, again: bool, window: &Window, cx: &mut Context<Self>) {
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

    fn copy(&mut self, cx: &mut Context<Self>) {
        let text = self.text[self.selected()].to_string();
        let Some(by_hand) = self.by_hand.clone().filter(|_| !text.is_empty()) else {
            return;
        };
        let secret = self.secret;
        let copying = cx.background_spawn(async move { by_hand.copy(&text, secret) });
        cx.spawn(async move |me, cx| {
            if copying.await.is_err() {
                me.update(cx, |_, cx| {
                    cx.emit(FieldEvent::Trouble("That couldn't be copied. Try again."));
                })
                .ok();
            }
        })
        .detach();
    }

    fn paste(&mut self, window: &Window, cx: &mut Context<Self>) {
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
                Err(why) => cx.emit(FieldEvent::Trouble(match why {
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

    fn before(&self, at: usize) -> usize {
        self.text[..at]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    }
    fn after(&self, at: usize) -> usize {
        self.text[at..]
            .graphemes(true)
            .next()
            .map_or(at, |g| at + g.len())
    }
    fn word_before(&self, at: usize) -> usize {
        self.text[..at]
            .unicode_word_indices()
            .next_back()
            .map_or(0, |(i, _)| i)
    }
    fn word_after(&self, at: usize) -> usize {
        let next = self.text[at..].unicode_word_indices().next();
        next.map_or(self.text.len(), |(i, w)| at + i + w.len())
    }

    /// Left or right. A selection collapses to its end first.
    fn step(&mut self, back: bool, window: &Window, cx: &mut Context<Self>) {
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
    fn cut_to(&mut self, to: usize, window: &Window, cx: &mut Context<Self>) {
        let mut range = self.selected();
        if range.is_empty() {
            range = to.min(self.caret)..to.max(self.caret);
        }
        if !range.is_empty() {
            self.marked = None;
            self.replace(range, "", window, cx);
        }
    }

    fn index_at(&self, position: Point<Pixels>) -> usize {
        match (&self.bounds, &self.line) {
            (Some(b), Some(line)) if !self.text.is_empty() => line
                .closest_index_for_x(position.x - b.left() + self.scrolled)
                .min(self.text.len()),
            _ => 0,
        }
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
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

    fn mouse_move(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.dragging {
            self.put_caret(self.index_at(e.position), true, window, cx);
        }
    }

    fn range_of_utf16(&self, r: &Range<usize>) -> Range<usize> {
        let at = |target: usize| {
            let mut units = 0;
            for (i, c) in self.text.char_indices() {
                if units >= target {
                    return i;
                }
                units += c.len_utf16();
            }
            self.text.len()
        };
        at(r.start)..at(r.end)
    }

    fn to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        let at = |i: usize| self.text[..i].encode_utf16().count();
        at(r.start)..at(r.end)
    }
}

/// A link from a chat may come with line breaks around it.
fn one_line(text: &str) -> String {
    text.trim_matches(['\r', '\n']).replace(['\r', '\n'], " ")
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let r = self.range_of_utf16(&range);
        *actual = Some(self.to_utf16(&r));
        Some(self.text[r].into())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let range = self.to_utf16(&self.selected());
        Some(UTF16Selection {
            range,
            reversed: self.caret < self.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(|r| self.range_of_utf16(&r));
        let range = range.or(self.marked.take()).unwrap_or(self.selected());
        self.marked = None;
        self.replace(range, &one_line(new), window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(|r| self.range_of_utf16(&r));
        let range = range.or(self.marked.take()).unwrap_or(self.selected());
        let start = range.start;
        self.replace(range, new, window, cx);
        self.marked = (!new.is_empty()).then(|| start..start + new.len());
        if let Some(s) = selected {
            // Counted from where the new text begins.
            let base = self.to_utf16(&(start..start)).start;
            let r = self.range_of_utf16(&(base + s.start..base + s.end));
            (self.anchor, self.caret) = (r.start, r.end);
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let line = self.line.as_ref()?;
        let r = self.range_of_utf16(&range);
        let x = |i| bounds.left() - self.scrolled + line.x_for_index(i);
        Some(Bounds::from_corners(
            point(x(r.start), bounds.top()),
            point(x(r.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let i = self.index_at(at);
        Some(self.to_utf16(&(i..i)).start)
    }
}

impl Render for Field {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        let focused = self.focus.is_focused(window);
        let me = cx.entity();
        // A reader learns the caret and the selection from a text run inside the
        // field. Without one it can only read the value as a whole.
        let lengths: Vec<u8> = self
            .text
            .graphemes(true)
            .map(|g| g.len().try_into().unwrap_or(u8::MAX))
            .collect();
        let place = |i: usize| self.text[..i].graphemes(true).count();
        let (anchor, caret) = (place(self.anchor), place(self.caret));
        let value: SharedString = self.text.clone().into();
        let spoken = value.clone();
        div()
            .id(self.id)
            .role(Role::TextInput)
            .aria_label(self.label.clone())
            .aria_value(value)
            .aria_placeholder(self.placeholder.clone())
            .a11y_synthetic_children(move |b| {
                let id = b.synthetic_node_id("text");
                let mut run = accesskit::Node::new(Role::TextRun);
                run.set_value(spoken.to_string());
                run.set_character_lengths(lengths);
                if b.push_child(id, run) {
                    let at = |i| accesskit::TextPosition {
                        node: id,
                        character_index: i,
                    };
                    b.parent_node()
                        .set_text_selection(accesskit::TextSelection {
                            anchor: at(anchor),
                            focus: at(caret),
                        });
                }
            })
            .on_a11y_action(AccessibleAction::SetValue, {
                let me = me.downgrade();
                move |data, _, cx| {
                    if let Some(accesskit::ActionData::Value(v)) = data {
                        me.update(cx, |f, cx| f.set_text(v, cx)).ok();
                    }
                }
            })
            .track_focus(&self.focus)
            .key_context("Field")
            .on_action(cx.listener(|f, _: &Backspace, w, cx| f.cut_to(f.before(f.caret), w, cx)))
            .on_action(cx.listener(|f, _: &Delete, w, cx| f.cut_to(f.after(f.caret), w, cx)))
            .on_action(
                cx.listener(|f, _: &DeleteWord, w, cx| f.cut_to(f.word_before(f.caret), w, cx)),
            )
            .on_action(
                cx.listener(|f, _: &DeleteNextWord, w, cx| f.cut_to(f.word_after(f.caret), w, cx)),
            )
            .on_action(cx.listener(|f, _: &DeleteToStart, w, cx| f.cut_to(0, w, cx)))
            .on_action(cx.listener(|f, _: &DeleteToEnd, w, cx| f.cut_to(f.text.len(), w, cx)))
            .on_action(cx.listener(|f, _: &Left, w, cx| f.step(true, w, cx)))
            .on_action(cx.listener(|f, _: &Right, w, cx| f.step(false, w, cx)))
            .on_action(cx.listener(|f, _: &WordLeft, w, cx| {
                f.put_caret(f.word_before(f.caret), false, w, cx);
            }))
            .on_action(cx.listener(|f, _: &WordRight, w, cx| {
                f.put_caret(f.word_after(f.caret), false, w, cx);
            }))
            .on_action(cx.listener(|f, _: &Start, w, cx| f.put_caret(0, false, w, cx)))
            .on_action(cx.listener(|f, _: &End, w, cx| f.put_caret(f.text.len(), false, w, cx)))
            .on_action(cx.listener(|f, _: &SelectLeft, w, cx| {
                f.put_caret(f.before(f.caret), true, w, cx);
            }))
            .on_action(cx.listener(|f, _: &SelectRight, w, cx| {
                f.put_caret(f.after(f.caret), true, w, cx);
            }))
            .on_action(cx.listener(|f, _: &SelectWordLeft, w, cx| {
                f.put_caret(f.word_before(f.caret), true, w, cx);
            }))
            .on_action(cx.listener(|f, _: &SelectWordRight, w, cx| {
                f.put_caret(f.word_after(f.caret), true, w, cx);
            }))
            .on_action(cx.listener(|f, _: &SelectStart, w, cx| f.put_caret(0, true, w, cx)))
            .on_action(
                cx.listener(|f, _: &SelectEnd, w, cx| f.put_caret(f.text.len(), true, w, cx)),
            )
            .on_action(cx.listener(|f, _: &SelectAll, w, cx| {
                f.anchor = 0;
                f.put_caret(f.text.len(), true, w, cx);
            }))
            .on_action(cx.listener(|f, _: &Undo, w, cx| f.undo(false, w, cx)))
            .on_action(cx.listener(|f, _: &Redo, w, cx| f.undo(true, w, cx)))
            .on_action(cx.listener(|f, _: &Copy, _, cx| f.copy(cx)))
            .on_action(cx.listener(|f, _: &Cut, w, cx| {
                f.copy(cx);
                f.cut_to(f.caret, w, cx);
            }))
            .on_action(cx.listener(|f, _: &Paste, w, cx| f.paste(w, cx)))
            .on_action(cx.listener(|_, _: &Submit, _, cx| cx.emit(FieldEvent::Submitted)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|f, _, _, _| f.dragging = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|f, _, _, _| f.dragging = false),
            )
            .cursor_text()
            .w_full()
            .h(CONTROL)
            .px(S2)
            .flex()
            .items_center()
            .rounded(RADIUS)
            .bg(t.field)
            .border_1()
            .border_color(t.line)
            // A field shows its ring however it got the focus, as on the Mac.
            .when(focused, |d| d.shadow(crate::controls::ring(&t)))
            .child(Line(me))
    }
}

/// The text itself.
struct Line(Entity<Field>);

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = (ShapedLine, bool);

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (ShapedLine, bool) {
        let t = Theme::get(cx);
        let style = window.text_style();
        let field = self.0.read(cx);
        let empty = field.text.is_empty();
        let shown: SharedString = if empty {
            field.placeholder.clone()
        } else {
            field.text.clone().into()
        };
        let run = |len, underline: bool| TextRun {
            len,
            font: style.font(),
            color: if empty { t.quiet } else { t.text },
            background_color: None,
            underline: underline.then(|| UnderlineStyle {
                thickness: px(1.),
                ..Default::default()
            }),
            strikethrough: None,
        };
        let marked = field.marked.clone().unwrap_or(0..0);
        let runs = [
            run(marked.start, false),
            run(marked.len(), true),
            run(shown.len() - marked.end, false),
        ];
        let runs: Vec<_> = runs.into_iter().filter(|r| r.len > 0).collect();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(shown, font_size, &runs, None);
        // Keep the caret in sight.
        let caret = line.x_for_index(if empty { 0 } else { field.caret });
        let room = bounds.size.width - px(2.);
        self.0.update(cx, |f, _| {
            f.scrolled = f.scrolled.min(caret).max(caret - room).max(px(0.));
        });
        (line, empty)
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (line, empty): &mut (ShapedLine, bool),
        window: &mut Window,
        cx: &mut App,
    ) {
        let t = Theme::get(cx);
        let field = self.0.read(cx);
        let focus = field.focus.clone();
        let (selected, caret, scrolled) = (field.selected(), field.caret, field.scrolled);
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let focused = focus.is_focused(window);
        let at = |i: usize| bounds.left() - scrolled + line.x_for_index(if *empty { 0 } else { i });
        let clip = gpui::ContentMask { bounds };
        window.with_content_mask(Some(clip), |window| {
            if !selected.is_empty() && !*empty {
                let from = point(at(selected.start), bounds.top());
                let area = Bounds::from_corners(from, point(at(selected.end), bounds.bottom()));
                window.paint_quad(fill(
                    area,
                    t.accent.opacity(if focused { 0.35 } else { 0.15 }),
                ));
            }
            let origin = point(bounds.left() - scrolled, bounds.top());
            let _ = line.paint(
                origin,
                window.line_height(),
                gpui::TextAlign::Left,
                None,
                window,
                cx,
            );
            if focused && selected.is_empty() {
                let bar = Bounds::new(
                    point(at(caret), bounds.top()),
                    size(px(1.5), bounds.size.height),
                );
                window.paint_quad(fill(bar, t.accent));
            }
        });
        let line = line.clone();
        self.0.update(cx, |f, _| {
            f.line = Some(line);
            f.bounds = Some(bounds);
        });
    }
}
