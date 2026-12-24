//! What a field looks like, and what a screen reader learns from it.

use super::*;
use crate::{controls::ring, theme::*};
use gpui::{
    AccessibleAction, Div, Element, ElementId, ElementInputHandler, Entity, GlobalElementId,
    InspectorElementId, LayoutId, MouseButton, Role, Stateful, Style, TextRun, UnderlineStyle,
    Window, accesskit, div, fill, point, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

impl Render for Field {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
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
            .map(|field| on_keys(field, cx))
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
            .h(CONTROL_HEIGHT)
            .px(SPACE_S)
            .flex()
            .items_center()
            .rounded(RADIUS)
            .bg(theme.field)
            .border_1()
            .border_color(theme.line)
            // A field shows its ring however it got the focus, as on the Mac.
            .when(focused, |d| d.shadow(ring(&theme)))
            .child(Line(me))
    }
}

/// What each of the actions in [`keys`](super::keys) does.
fn on_keys(field: Stateful<Div>, cx: &Context<Field>) -> Stateful<Div> {
    field
        .on_action(cx.listener(|f, _: &Backspace, w, cx| f.cut_to(f.before(f.caret), w, cx)))
        .on_action(cx.listener(|f, _: &Delete, w, cx| f.cut_to(f.after(f.caret), w, cx)))
        .on_action(cx.listener(|f, _: &DeleteWord, w, cx| f.cut_to(f.word_before(f.caret), w, cx)))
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
        .on_action(cx.listener(|f, _: &SelectEnd, w, cx| f.put_caret(f.text.len(), true, w, cx)))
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
        let theme = Theme::get(cx);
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
            color: if empty { theme.quiet } else { theme.text },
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
        let theme = Theme::get(cx);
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
                    theme.accent.opacity(if focused { 0.35 } else { 0.15 }),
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
                window.paint_quad(fill(bar, theme.accent));
            }
        });
        let line = line.clone();
        self.0.update(cx, |f, _| {
            f.line = Some(line);
            f.bounds = Some(bounds);
        });
    }
}
