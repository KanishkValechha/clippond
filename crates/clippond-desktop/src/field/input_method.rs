//! What macOS asks and tells while an input method is at work. It counts in UTF-16.

use super::{Field, one_line};
use gpui::{Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window, point};
use std::ops::Range;

impl Field {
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
