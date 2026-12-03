use gpui::{Entity, TestAppContext, VisualTestContext};
use gpui_editor_codemirror::{EditError, Extension, READ_ONLY, transaction_filter};

use super::*;
use crate::{
    document::{Section, SectionKind},
    editor::{Newline, bind_keys},
};

fn draft<'a>(
    app: &'a mut TestAppContext,
    marked: &str,
    extension: Extension,
) -> (Entity<Editor>, &'a mut VisualTestContext) {
    let (before, after) = marked.split_once('§').unwrap();
    let source = format!("{before}{after}");
    let (editor, cx) = app.add_window_view(|window, cx| {
        Editor::with_native_extensions(source, extension, window, cx).unwrap()
    });
    cx.update(|window, cx| {
        bind_keys(cx);
        editor.update(cx, |editor, cx| {
            let fence = editor
                .markdown()
                .sections()
                .into_iter()
                .find(|section| {
                    section.kind == SectionKind::DraftCode
                        || matches!(section.preview, Some(BlockPreview::Code { .. }))
                })
                .unwrap()
                .source;
            editor.activate(
                Section::new(SectionKind::DraftCode, fence.clone(), fence),
                false,
                cx,
            );
            editor.move_to(before.len(), false, cx);
            window.focus(&editor.focus);
        });
    });
    cx.run_until_parked();
    (editor, cx)
}

#[gpui::test]
fn code_exit_preserves_crlf_fences_indent_and_existing_prose(cx: &mut TestAppContext) {
    let original = "# 文書\r\n\r\n```rust\r\nfn f() {§\r\n````  \r\nExisting.\r\n";
    let (editor, cx) = draft(cx, original, Extension::default());
    cx.simulate_keystrokes("enter");
    cx.update(|_, cx| {
        let editor = editor.read(cx);
        let exit = editor.code_exit.as_ref().unwrap();
        let indent = editor.source()[exit.blank.clone()]
            .strip_prefix("\r\n")
            .unwrap();
        assert!(!indent.is_empty() && horizontal_space(indent));
    });
    cx.simulate_keystrokes("enter");
    cx.simulate_input("下一步");
    cx.update(|_, cx| {
        let editor = editor.read(cx);
        assert_eq!(
            editor.source(),
            "# 文書\r\n\r\n```rust\r\nfn f() {\r\n````  \r\n\r\n下一步\r\n\r\nExisting.\r\n"
        );
        assert!(editor.active.is_none());
    });
}

#[gpui::test]
fn code_exit_reuses_line_breaks_after_the_fence(cx: &mut TestAppContext) {
    for (suffix, expected) in [("\n", "\n\n"), ("\n\n\n\nAfter", "\n\n\n\nAfter")] {
        let marked = format!("```\nlet x = 1;§\n```{suffix}");
        let (editor, cx) = draft(cx, &marked, Extension::default());
        cx.simulate_keystrokes("enter enter");
        cx.update(|_, cx| {
            let editor = editor.read(cx);
            assert_eq!(editor.source(), format!("```\nlet x = 1;\n```{expected}"));
            assert_eq!(
                &editor.source()[..editor.cursor()],
                "```\nlet x = 1;\n```\n\n"
            );
            assert!(editor.active.is_none());
        });
    }
}

#[gpui::test]
fn code_exit_preserves_ordinary_newlines(cx: &mut TestAppContext) {
    for marked in [
        "```\none§\ntwo\n```",
        "```\none\n§\n```",
        "```\n§\n```",
        "```\none§",
        "```\none§\n    ```",
        "```\none§\n``",
    ] {
        let (editor, cx) = draft(cx, marked, Extension::default());
        cx.simulate_keystrokes("enter enter");
        cx.update(|_, cx| {
            let editor = editor.read(cx);
            assert_eq!(editor.source(), marked.replace('§', "\n\n"));
            assert!(editor.active.is_some(), "{marked}");
        });
    }
}

#[gpui::test]
fn code_exit_cancels_after_selection_or_edit_even_at_the_same_position(cx: &mut TestAppContext) {
    for keys in ["left right", "x backspace", "shift-left"] {
        let (editor, cx) = draft(cx, "```\none§\n```", Extension::default());
        cx.simulate_keystrokes("enter");
        cx.update(|_, cx| assert!(editor.read(cx).code_exit.is_some()));
        cx.simulate_keystrokes(keys);
        cx.update(|_, cx| assert!(editor.read(cx).code_exit.is_none()));
        cx.simulate_keystrokes("enter");
        cx.update(|_, cx| assert!(editor.read(cx).active.is_some()));
    }
}

#[gpui::test]
fn code_exit_keeps_marked_text_when_the_editor_receives_enter(cx: &mut TestAppContext) {
    let (editor, cx) = draft(cx, "```\none§\n```", Extension::default());
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.replace_and_mark_text_in_range(None, "中文", None, window, cx);
            assert!(editor.is_composing());
            assert!(editor.code_exit.is_none());
        });
    });
    let marked = cx.update(|_, cx| editor.read(cx).source().to_owned());
    cx.dispatch_action(Newline);
    cx.update(|_, cx| {
        let editor = editor.read(cx);
        assert!(editor.active.is_some());
        assert!(editor.is_composing());
        assert_eq!(editor.source(), marked);
    });
}

#[gpui::test]
fn code_exit_does_not_change_disabled_or_read_only_input(cx: &mut TestAppContext) {
    let marked = "```\none§\n```";
    let (editor, cx) = draft(cx, marked, READ_ONLY.of(true));
    cx.simulate_keystrokes("enter enter");
    cx.update(|_, cx| {
        let editor = editor.read(cx);
        assert_eq!(editor.source(), marked.replace('§', ""));
        assert!(editor.code_exit.is_none());
    });

    let (editor, cx) = draft(cx, marked, Extension::default());
    cx.simulate_keystrokes("enter");
    cx.update(|_, cx| {
        editor.update(cx, |editor, cx| {
            assert!(editor.code_exit.is_some());
            editor.set_input_enabled(false, cx);
        });
    });
    cx.simulate_keystrokes("enter");
    cx.update(|_, cx| {
        let editor = editor.read(cx);
        assert_eq!(editor.source(), marked.replace('§', "\n"));
        assert!(editor.active.is_some());
        assert!(editor.code_exit.is_none());
    });
}

#[gpui::test]
fn code_exit_does_not_change_plain_text_newlines(cx: &mut TestAppContext) {
    let source = "```\none\n```";
    let (editor, cx) = draft(cx, "```\none§\n```", Extension::default());
    cx.update(|_, cx| {
        editor.update(cx, |editor, _| {
            editor.finish_active();
            editor.set_path(Some("note.txt".into()), None);
            editor.set_selection(7, 7);
            assert_eq!(editor.source(), source);
        });
    });
    cx.simulate_keystrokes("enter enter");
    cx.update(|_, cx| {
        let editor = editor.read(cx);
        assert_eq!(editor.source(), "```\none\n\n\n```");
        assert!(editor.code_exit.is_none());
    });
}

#[gpui::test]
fn code_exit_does_not_partially_apply_a_rejected_edit(cx: &mut TestAppContext) {
    for rewrite in [false, true] {
        let filter = transaction_filter(move |_, transaction| {
            if transaction.changes().changes().count() != 2 {
                Ok(transaction)
            } else if rewrite {
                Ok(transaction.with_selection(EditorSelection::single(0, 0)))
            } else {
                Err(EditError::InvalidRange)
            }
        });
        let (editor, cx) = draft(cx, "```\none§\n```", filter);
        cx.simulate_keystrokes("enter");
        let selection = cx.update(|_, cx| editor.read(cx).selection());
        cx.simulate_keystrokes("enter");
        cx.update(|_, cx| {
            let editor = editor.read(cx);
            assert_eq!(editor.source(), "```\none\n\n```");
            assert_eq!(editor.selection(), selection);
            assert!(editor.active.is_some());
            assert_eq!(
                editor.message.as_deref(),
                Some("Cannot leave this code block")
            );
        });
    }
}
