use gpui::{Context, Keystroke, Window};
use gpui_editor_codemirror::SelectionRange;

use super::{EditScope, Editor};
use crate::document::{Document, Markdown, Section, SectionKind};

#[derive(Clone, Copy)]
pub(super) enum Command {
    Heading,
    Bullet,
    Bold,
    Italic,
    Add(SectionKind),
    EditLink,
    RemoveItem,
}

fn can_edit_as_item(kind: SectionKind) -> bool {
    matches!(
        kind,
        SectionKind::FrontMatter
            | SectionKind::Mermaid
            | SectionKind::InlineMath
            | SectionKind::DisplayMath
            | SectionKind::Image
            | SectionKind::Link
    )
}

fn source_selection(section: &mut Section, select: bool) -> SelectionRange {
    if matches!(section.kind, SectionKind::Image | SectionKind::Link) {
        section.content = section.source.clone();
    }
    let head = section.content.start;
    let anchor = if select { section.content.end } else { head };
    SelectionRange::new(anchor, head)
}

impl Editor {
    pub(super) fn complete_code_fence(&mut self, offset: usize, cx: &mut Context<Self>) -> bool {
        if !self.input_enabled || self.active.is_some() || !self.is_markdown() {
            return false;
        }
        let source = self.source();
        let line_start = source[..offset].rfind('\n').map_or(0, |index| index + 1);
        let Some(indent) = source[line_start..offset].strip_suffix("``") else {
            return false;
        };
        let suffix = &source[offset..];
        if indent.len() > 3 || !indent.bytes().all(|byte| byte == b' ') {
            return false;
        }
        let ending = if suffix.starts_with("\r\n")
            || (suffix.is_empty() && source[..line_start].ends_with("\r\n"))
        {
            "\r\n"
        } else if suffix.is_empty() || suffix.starts_with('\n') {
            "\n"
        } else {
            return false;
        };
        let start = offset - 2;
        let mut candidate = Document::new(source.to_owned());
        if candidate.replace(offset..offset, "`").is_err()
            || !candidate.sections().iter().any(|section| {
                section.kind == SectionKind::DraftCode && section.source.start == start
            })
        {
            return false;
        }
        self.replace_and_finish(
            EditScope::Active,
            offset..offset,
            &format!("`{ending}{ending}{indent}```"),
            |_, selection, active| {
                let draft = start..selection.head();
                *active = Some(Section::new(SectionKind::DraftCode, draft.clone(), draft));
                let caret = offset + 1 + ending.len();
                *selection = SelectionRange::new(caret, caret);
            },
            cx,
        )
    }

    pub(super) fn activate(&mut self, mut section: Section, select: bool, cx: &mut Context<Self>) {
        let selection = source_selection(&mut section, select);
        self.activate_at(section, selection, cx);
    }

    pub(super) fn activate_at(
        &mut self,
        section: Section,
        selection: SelectionRange,
        cx: &mut Context<Self>,
    ) {
        self.set_selection(selection.anchor(), selection.head());
        self.active = Some(section);
        self.source_syntax = None;
        self.upstream = false;
        self.reveal_caret = true;
        self.preferred_x = None;
        self.finish_composition();
        self.message = None;
        cx.notify();
    }

    pub(super) fn command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use SectionKind as K;
        if !self.input_enabled || !self.is_markdown() {
            return;
        }
        window.focus(&self.focus);
        self.message = None;
        match command {
            Command::Heading => self.block(K::Heading, "# ", cx),
            Command::Bullet => self.block(K::Bullet, "- ", cx),
            Command::Bold => self.inline(K::Strong, "**", cx),
            Command::Italic => self.inline(K::Emphasis, "*", cx),
            Command::Add(kind) => self.insert(kind, cx),
            Command::EditLink => {
                if let Some(link) = self.section_at_cursor(|kind| kind == K::Link) {
                    self.activate(link, false, cx);
                } else {
                    self.message =
                        Some("Place the caret next to the link, then select Edit link".into());
                }
            }
            Command::RemoveItem => {
                if let Some(section) = self
                    .active
                    .clone()
                    .or_else(|| self.section_at_cursor(can_edit_as_item))
                {
                    let scope = if section.kind == K::DraftCode {
                        EditScope::Active
                    } else {
                        EditScope::Document
                    };
                    self.replace_and_finish(scope, section.source, "", |_, _, _| {}, cx);
                } else {
                    self.message = Some(
                        "Place the caret next to an item or click it before removing it".into(),
                    );
                }
            }
        }
        cx.notify();
    }

    fn section_at_cursor(&self, predicate: impl Fn(SectionKind) -> bool) -> Option<Section> {
        self.markdown().sections().into_iter().find(|section| {
            predicate(section.kind)
                && section.source.start <= self.cursor()
                && self.cursor() <= section.source.end
        })
    }

    fn insert(&mut self, kind: SectionKind, cx: &mut Context<Self>) {
        use SectionKind as K;
        if kind == K::FrontMatter
            && let Some(section) = self
                .markdown()
                .sections()
                .into_iter()
                .find(|it| it.kind == kind)
        {
            self.activate(section, false, cx);
            return;
        }
        let (range, snippet, probe) = match kind {
            K::FrontMatter => (0..0, "---\ntitle: Document\n---\n\n".into(), 0),
            K::Mermaid | K::DisplayMath => {
                let source = self.source();
                let end = self.cursor()
                    + source[self.cursor()..]
                        .find('\n')
                        .unwrap_or(source.len() - self.cursor());
                let body = if kind == K::Mermaid {
                    "```mermaid\nflowchart LR\n    A[Start] --> B[End]\n```"
                } else {
                    "$$\nx^2\n$$"
                };
                (end..end, format!("\n\n{body}\n\n"), end + 2)
            }
            K::InlineMath => {
                let selection = self.selection();
                let body = if selection.is_empty() {
                    "x^2"
                } else {
                    &self.source()[selection.clone()]
                };
                let probe = selection.start;
                let snippet = format!("${body}$");
                let mut source = self.source().to_owned();
                source.replace_range(selection.clone(), &snippet);
                let wrapped = probe..probe + snippet.len();
                if !Document::new(source)
                    .sections()
                    .iter()
                    .any(|section| section.kind == K::InlineMath && section.source == wrapped)
                {
                    self.message = Some(
                        "Cannot insert inline math here. Select text within one paragraph or choose More tools → Display formula."
                            .into(),
                    );
                    return;
                }
                (selection, snippet, probe)
            }
            K::Image | K::Link => {
                let (prefix, placeholder, destination) = if kind == K::Image {
                    ("!", "Image", "image.png")
                } else {
                    ("", "Link", "https://example.com")
                };
                let selection = self.selection();
                let label = if selection.is_empty() {
                    placeholder
                } else {
                    &self.source()[selection.clone()]
                };
                let label = label
                    .replace('\\', "\\\\")
                    .replace(['\r', '\n'], " ")
                    .replace('[', "\\[")
                    .replace(']', "\\]");
                let probe = selection.start;
                (
                    selection,
                    format!("{prefix}[{label}]({destination})"),
                    probe,
                )
            }
            _ => return,
        };
        self.replace_and_finish(
            EditScope::Document,
            range,
            &snippet,
            |source, selection, active| {
                *active = Markdown::new(source)
                    .sections()
                    .into_iter()
                    .find(|section| section.kind == kind && section.source.start == probe);
                if let Some(section) = active {
                    *selection = source_selection(section, true);
                }
            },
            cx,
        );
    }

    fn block(&mut self, kind: SectionKind, marker: &str, cx: &mut Context<Self>) {
        let source = self.source();
        let cursor = self.selection().start;
        let start = source[..cursor].rfind('\n').map_or(0, |index| index + 1);
        let existing = self.markdown().sections().into_iter().find(|section| {
            matches!(section.kind, SectionKind::Heading | SectionKind::Bullet)
                && section.source.start == start
        });
        if let Some(section) = existing {
            let prefix = &source[section.source.start..section.content.start];
            if prefix.contains('\n') || prefix.is_empty() {
                self.message =
                    Some("This block's existing marker cannot be changed in place".into());
            } else {
                let replacement = if kind == section.kind { "" } else { marker };
                let suffix = &source[section.content.end..section.source.end];
                let suffix_marker = suffix.trim();
                if section.kind == SectionKind::Heading
                    && !suffix_marker.is_empty()
                    && suffix_marker.bytes().all(|byte| byte == b'#')
                {
                    let newline = &suffix[suffix.trim_end_matches(['\r', '\n']).len()..];
                    let body = &source[section.content.clone()];
                    let text = format!("{replacement}{body}{newline}");
                    self.replace(section.source, &text, cx);
                } else {
                    self.replace(start..section.content.start, replacement, cx);
                }
            }
        } else {
            let trailing = if source
                .as_bytes()
                .get(start)
                .is_none_or(|byte| *byte == b'\n')
            {
                "Text"
            } else {
                ""
            };
            self.replace(start..start, &format!("{marker}{trailing}"), cx);
        }
    }

    pub(super) fn keyboard_inline_format(
        &mut self,
        key: &Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        use SectionKind as K;

        let (kind, marker) = match key.key.as_str() {
            "b" => (K::Strong, "**"),
            "i" => (K::Emphasis, "*"),
            _ => return false,
        };
        if !key.modifiers.secondary()
            || key.modifiers.number_of_modifiers() != 1
            || !self.input_enabled
            || self.view.state().read_only()
            || self.is_composing()
            || self.is_reviewing_changes()
            || self.active.is_some()
            || !self.is_markdown()
            || self.has_multiple_selections()
        {
            return false;
        }
        let selection = self.selection();
        if self.source()[selection.clone()].trim().is_empty() {
            return false;
        }
        let sections = self.markdown().sections();
        if sections.iter().any(|section| {
            section.source.start < selection.end
                && selection.start < section.source.end
                && !matches!(
                    section.kind,
                    K::Heading | K::Bullet | K::Strong | K::Emphasis
                )
        }) {
            return false;
        }
        self.format_inline(kind, marker, &sections, true, cx)
    }

    fn inline(&mut self, kind: SectionKind, marker: &str, cx: &mut Context<Self>) {
        let sections = self.markdown().sections();
        self.format_inline(kind, marker, &sections, false, cx);
    }

    fn format_inline(
        &mut self,
        kind: SectionKind,
        marker: &str,
        sections: &[Section],
        require_rendered_style: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let selection = self.selection();
        if let Some(section) = sections.iter().find(|section| {
            section.kind == kind
                && section.content.start <= selection.start
                && section.content.end >= selection.end
        }) {
            let content = self.source()[section.content.clone()].to_owned();
            return self.replace(section.source.clone(), &content, cx);
        }
        if selection.is_empty() {
            let start = selection.start;
            return self.replace_and_finish(
                EditScope::Active,
                selection,
                &format!("{marker}text{marker}"),
                |_, selection, _| {
                    let anchor = start + marker.len();
                    *selection = SelectionRange::new(anchor, anchor + "text".len());
                },
                cx,
            );
        }
        // Apply an inline style to each selected line separately; inline Markdown
        // delimiters cannot enclose a blank line.
        let blocks = sections
            .iter()
            .filter(|section| matches!(section.kind, SectionKind::Heading | SectionKind::Bullet))
            .collect::<Vec<_>>();
        let source = &self.source()[selection.clone()];
        let mut content = String::new();
        let mut styled = Vec::new();
        let mut start = selection.start;
        for line in source.split_inclusive('\n') {
            let end = start + line.len();
            let mut text_start = start;
            let mut text_end = end;
            for block in blocks
                .iter()
                .filter(|block| block.source.start < end && block.source.end > start)
            {
                text_start = text_start.max(block.content.start).min(end);
                if block.kind == SectionKind::Heading {
                    text_end = text_end.min(block.content.end).max(text_start);
                }
            }
            let editable = &line[text_start - start..text_end - start];
            let value = editable.trim();
            if value.is_empty() {
                content.push_str(line);
            } else {
                let left = text_start - start + editable.len() - editable.trim_start().len();
                content.push_str(&line[..left]);
                let from = selection.start + content.len();
                content.push_str(marker);
                content.push_str(value);
                content.push_str(marker);
                if require_rendered_style {
                    styled.push(from..selection.start + content.len());
                }
                content.push_str(&line[left + value.len()..]);
            }
            start = end;
        }
        if require_rendered_style {
            if styled.is_empty() {
                return false;
            }
            // Delimiter rules can leave inserted asterisks visible instead of applying the style.
            let mut proposed = self.source().to_owned();
            proposed.replace_range(selection.clone(), &content);
            let mut parsed = Markdown::new(&proposed)
                .sections()
                .into_iter()
                .filter(|section| section.kind == kind);
            // Both sets of ranges follow source order.
            if !styled
                .into_iter()
                .all(|range| parsed.any(|section| section.source == range))
            {
                return false;
            }
        }
        self.replace(selection, &content, cx)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{EntityInputHandler as _, TestAppContext};
    use gpui_editor_codemirror::{EditorSelection, READ_ONLY};

    use super::*;
    use crate::editor::bind_keys;

    #[gpui::test]
    fn inline_formatting_shortcuts_remove_the_selected_style_in_one_undo_step(
        cx: &mut TestAppContext,
    ) {
        for (key, marker) in [("secondary-b", "**"), ("secondary-i", "*")] {
            let source = format!("{marker}文字{marker}\r\n\r\nKeep");
            let (editor, cx) =
                cx.add_window_view(|window, cx| Editor::new(source.clone(), window, cx));
            cx.update(|window, cx| {
                bind_keys(cx);
                editor.update(cx, |editor, _| {
                    editor.set_selection(marker.len(), marker.len() + "文字".len());
                    window.focus(&editor.focus);
                });
            });
            cx.simulate_keystrokes(key);
            cx.update(|_, cx| {
                let editor = editor.read(cx);
                assert_eq!(editor.source(), "文字\r\n\r\nKeep");
                assert_eq!(editor.view.undo_depth(), 1);
            });
            cx.simulate_keystrokes("secondary-z");
            cx.update(|_, cx| assert_eq!(editor.read(cx).source(), source));
        }
    }

    #[gpui::test]
    fn inline_formatting_shortcuts_leave_ineligible_selections_unchanged(cx: &mut TestAppContext) {
        for (source, file, selected, read_only) in [
            ("Text", "note.md", false, false),
            ("Text", "note.txt", true, false),
            ("Text", "note.md", true, true),
            ("Plain\n\n```rust\nlet n = 1;\n```", "note.md", true, false),
            ("```mermaid\nflowchart LR\nA --> B", "note.md", true, false),
            ("Text `code`", "note.md", true, false),
        ] {
            let (editor, cx) = cx.add_window_view(|window, cx| {
                Editor::with_native_extensions(source.into(), READ_ONLY.of(read_only), window, cx)
                    .unwrap()
            });
            let range = 0..if selected { source.len() } else { 0 };
            cx.update(|window, cx| {
                bind_keys(cx);
                editor.update(cx, |editor, _| {
                    editor.set_path(Some(file.into()), None);
                    editor.set_selection(range.start, range.end);
                    window.focus(&editor.focus);
                });
            });
            cx.simulate_keystrokes("secondary-b secondary-i");
            cx.update(|_, cx| {
                let editor = editor.read(cx);
                assert_eq!(editor.source(), source);
                assert_eq!(editor.selection(), range);
                assert!(!editor.view.can_undo());
            });
        }
    }

    #[gpui::test]
    fn inline_formatting_shortcuts_do_not_insert_literal_markers_or_collapse_spaces(
        cx: &mut TestAppContext,
    ) {
        let across_paragraphs = "foo-bar\r\n\r\nNext";
        for (source, range) in [
            ("foo-bar", 3..4),
            ("a b", 1..2),
            (across_paragraphs, 3..across_paragraphs.len()),
        ] {
            let (editor, cx) =
                cx.add_window_view(|window, cx| Editor::new(source.into(), window, cx));
            cx.update(|window, cx| {
                bind_keys(cx);
                editor.update(cx, |editor, _| {
                    editor.set_selection(range.start, range.end);
                    window.focus(&editor.focus);
                });
            });
            cx.simulate_keystrokes("secondary-b");
            cx.update(|_, cx| {
                let editor = editor.read(cx);
                assert_eq!(editor.source(), source);
                assert_eq!(editor.selection(), range);
                assert!(!editor.view.can_undo());
            });
        }
    }

    #[gpui::test]
    fn inline_formatting_shortcuts_ignore_multiple_selections_and_composition(
        cx: &mut TestAppContext,
    ) {
        for composing in [false, true] {
            let (editor, cx) =
                cx.add_window_view(|window, cx| Editor::new("one two".into(), window, cx));
            let (before, selection, undo_depth) = cx.update(|window, cx| {
                bind_keys(cx);
                editor.update(cx, |editor, cx| {
                    window.focus(&editor.focus);
                    if composing {
                        editor.replace_and_mark_text_in_range(None, "測試", Some(0..2), window, cx);
                        assert!(editor.is_composing() && !editor.selection().is_empty());
                    } else {
                        let selection = EditorSelection::new(
                            vec![SelectionRange::new(0, 3), SelectionRange::new(4, 7)],
                            1,
                        )
                        .unwrap();
                        editor.view.set_selection(selection).unwrap();
                    }
                    (
                        editor.source().to_owned(),
                        editor.view.state().selection().clone(),
                        editor.view.undo_depth(),
                    )
                })
            });
            cx.simulate_keystrokes("secondary-b secondary-i");
            cx.update(|_, cx| {
                let editor = editor.read(cx);
                assert_eq!(editor.source(), before);
                assert_eq!(editor.is_composing(), composing);
                assert_eq!(editor.view.state().selection(), &selection);
                assert_eq!(editor.view.undo_depth(), undo_depth);
            });
        }
    }

    #[gpui::test]
    fn fence_completion_preserves_crlf_and_does_not_duplicate_a_closer(cx: &mut TestAppContext) {
        for (at_caret, expected) in [
            (
                "Before\r\n  ``|\r\nAfter",
                Some("Before\r\n  ```\r\n\r\n  ```\r\nAfter"),
            ),
            ("``|\nbody\n```", None),
            ("```\nbody\n``|", None),
        ] {
            let (before, after) = at_caret.split_once('|').unwrap();
            let offset = before.len();
            let source = format!("{before}{after}");
            let (editor, cx) =
                cx.add_window_view(|window, cx| Editor::new(source.clone(), window, cx));
            cx.update(|_, cx| {
                editor.update(cx, |editor, cx| {
                    assert_eq!(editor.complete_code_fence(offset, cx), expected.is_some());
                    assert_eq!(editor.source(), expected.unwrap_or(&source));
                    if expected.is_some() {
                        assert_eq!(editor.selection(), offset + 3..offset + 3);
                    }
                });
            });
        }
    }

    #[gpui::test]
    fn activation_starts_vertical_movement_from_the_new_caret_column(cx: &mut TestAppContext) {
        let source = "---\ntitle: Document\nwidth: 120\n---";
        let (editor, cx) = cx.add_window_view(|window, cx| Editor::new(source.into(), window, cx));
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.preferred_x = Some(gpui::px(1_000.));
                editor.command(Command::Add(SectionKind::FrontMatter), window, cx);
                assert_eq!(editor.cursor(), source.find("title").unwrap());
                let layout = editor.shape(window, cx);
                let caret = layout.bounds_at(editor.cursor(), false).unwrap();
                let column = caret.left() - layout.origin.x;
                editor.layout = Some(layout);
                editor.move_vertical(true, false, cx);
                assert_eq!(editor.cursor(), source.find("width").unwrap());
                assert_eq!(editor.preferred_x, Some(column));
            });
        });
    }

    #[gpui::test]
    fn deleting_a_selection_in_link_source_preserves_visible_delimiters(cx: &mut TestAppContext) {
        let source = "[**x**](https://example.com)";
        let (editor, cx) = cx.add_window_view(|window, cx| Editor::new(source.into(), window, cx));
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.command(Command::EditLink, window, cx);
                assert_eq!(editor.active.as_ref().unwrap().kind, SectionKind::Link);
                editor.set_selection("[**".len(), "[**x".len());
                editor.remove(false, cx);
                assert_eq!(editor.source(), "[****](https://example.com)");
                assert!(editor.active.is_some());
            });
        });
    }

    #[gpui::test]
    fn rejects_unsupported_inline_math_selections_without_an_edit(cx: &mut TestAppContext) {
        for (prefix, body) in [
            ("Before ", "a\n\nb"),
            ("Before ", "a\r\n \t\r\nb"),
            ("Before ", "a$b"),
            (r"Before \", "a+b"),
        ] {
            let source = format!("{prefix}{body} after");
            let (editor, cx) =
                cx.add_window_view(|window, cx| Editor::new(source.clone(), window, cx));
            cx.update(|window, cx| {
                editor.update(cx, |editor, cx| {
                    let selection = prefix.len()..prefix.len() + body.len();
                    editor.set_selection(selection.start, selection.end);
                    editor.command(Command::Add(SectionKind::InlineMath), window, cx);
                    assert_eq!(editor.source(), source);
                    assert_eq!(editor.selection(), selection);
                    assert!(editor.active.is_none());
                    assert!(!editor.view.can_undo());
                    assert!(editor.message.as_deref().unwrap().contains("inline math"));
                });
            });
        }
    }

    #[gpui::test]
    fn inserts_inline_math_and_images_from_the_selection(cx: &mut TestAppContext) {
        for (kind, selected, expected) in [
            (SectionKind::InlineMath, "a+b", "$a+b$"),
            (SectionKind::InlineMath, "a\nb", "$a\nb$"),
            (
                SectionKind::Image,
                r"圖[例]\]",
                r"![圖\[例\]\\\]](image.png)",
            ),
        ] {
            let (editor, cx) = cx.add_window_view(|window, cx| {
                Editor::new(format!("Before {selected} after"), window, cx)
            });
            cx.update(|window, cx| {
                editor.update(cx, |editor, cx| {
                    editor.set_selection("Before ".len(), "Before ".len() + selected.len());
                    editor.command(Command::Add(kind), window, cx);
                    assert_eq!(editor.source(), format!("Before {expected} after"));
                    assert_eq!(
                        editor.active.as_ref().map(|section| section.kind),
                        Some(kind)
                    );
                });
            });
        }
    }
}
