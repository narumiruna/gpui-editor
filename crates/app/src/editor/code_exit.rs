use std::ops::Range;

use gpui::{Context, EntityInputHandler, Window};
use gpui_editor_codemirror::{Change, ChangeSet, EditorSelection, Transaction};

use super::{Editor, SourceIndent, preserve_markdown_edit};
use crate::document::{BlockPreview, Section, SectionKind};

#[cfg(test)]
mod tests;

pub(super) struct CodeExit {
    revision: u64,
    blank: Range<usize>,
}

impl Editor {
    pub(super) fn newline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let exit = self.code_exit.take();
        if self.is_composing()
            && self
                .active
                .as_ref()
                .is_some_and(|section| section.kind == SectionKind::DraftCode)
        {
            cx.propagate();
            return;
        }
        if self.accept_source_completion(None, cx) {
            return;
        }
        if exit.is_some_and(|exit| self.exit_code_block(exit, cx)) {
            return;
        }
        let tail = self.code_tail().and_then(|(active, body)| {
            let start = body.end;
            let line = self.source()[body].rsplit(['\r', '\n']).next()?;
            (!horizontal_space(line))
                .then(|| (self.view.state().text().clone(), start, active.source.end))
        });
        if !self.indent_source(SourceIndent::Newline, cx) && !self.edit_markup(false, cx) {
            self.replace_text_in_range(None, "\n", window, cx);
        }
        self.code_exit = tail.and_then(|(before, start, close)| {
            let end = self.cursor();
            let active = self.active.as_ref()?;
            let inserted = self.source().get(start..end)?;
            let ending = line_ending(inserted)?;
            (close.checked_add(inserted.len())? == active.source.end
                && before.slice(start..close)? == self.source().get(end..active.source.end)?
                && horizontal_space(&inserted[ending.len()..]))
            .then_some(CodeExit {
                revision: self.view.revision(),
                blank: start..end,
            })
        });
    }

    fn code_tail(&self) -> Option<(&Section, Range<usize>)> {
        let active = self.active.as_ref()?;
        if !self.input_enabled
            || self.view.state().read_only()
            || !self.is_markdown()
            || self.is_composing()
            || self.has_multiple_selections()
            || !self.selection().is_empty()
            || self.has_source_snippet()
        {
            return None;
        }
        let body = self.source_fence_with_unlabeled(true)?.body;
        (self.cursor() == body.end && body.end < active.content.end).then_some((active, body))
    }

    fn exit_code_block(&mut self, exit: CodeExit, cx: &mut Context<Self>) -> bool {
        if self.view.revision() != exit.revision || self.cursor() != exit.blank.end {
            return false;
        }
        let Some((active, body)) = self.code_tail() else {
            return false;
        };
        // A line that looks like a fence can still be part of the code body.
        if exit.blank.start < body.start
            || !self.markdown().sections().iter().any(|section| {
                section.source == active.source
                    && matches!(section.preview, Some(BlockPreview::Code { .. }))
            })
        {
            return false;
        }
        let close = active.source.end;
        let suffix = &self.source()[close..];
        let ending = if let Some(ending) = line_ending(suffix) {
            ending
        } else if suffix.is_empty() {
            let Some(ending) = line_ending(&self.source()[body.end..]) else {
                return false;
            };
            ending
        } else {
            return false;
        };
        let (insert, offset) = prose_breaks(suffix, ending);
        let caret = close - exit.blank.len() + offset;
        let mut changes = vec![Change::new(exit.blank, "")];
        if !insert.is_empty() {
            changes.push(Change::new(close..close, insert));
        }
        let changes = ChangeSet::new(changes).expect("the blank line precedes the closing fence");
        let transaction = Transaction::new(changes)
            .with_selection(EditorSelection::single(caret, caret))
            .with_scroll_into_view();
        self.finish_typing();
        let check = preserve_markdown_edit(&transaction, self.source().len(), None);
        match self
            .view
            .update_checked(transaction, self.active.clone(), check, |_| (None, None))
        {
            Ok(active) => {
                self.active = active;
                self.invalidate_edit_layout();
                self.message = None;
            }
            Err(_) => self.message = Some("Cannot leave this code block".into()),
        }
        cx.notify();
        true
    }
}

fn horizontal_space(text: &str) -> bool {
    text.bytes().all(|byte| matches!(byte, b' ' | b'\t'))
}

fn line_ending(text: &str) -> Option<&str> {
    ["\r\n", "\n", "\r"]
        .into_iter()
        .find(|ending| text.starts_with(ending))
}

fn prose_breaks(suffix: &str, ending: &str) -> (String, usize) {
    let mut ends = [0; 5];
    let mut count = 0;
    while count < 4 {
        let Some(next) = line_ending(&suffix[ends[count]..]) else {
            break;
        };
        ends[count + 1] = ends[count] + next.len();
        count += 1;
    }
    // Put the caret on a separate prose line without replacing existing breaks.
    let needed = if ends[count] == suffix.len() {
        2usize
    } else {
        4
    };
    let insert = needed.saturating_sub(count);
    let caret = insert.min(2) * ending.len() + ends[2usize.saturating_sub(insert)];
    (ending.repeat(insert), caret)
}
