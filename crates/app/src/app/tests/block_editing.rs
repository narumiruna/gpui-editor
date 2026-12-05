#[path = "../../../tests/e2e/fixture.rs"]
mod fixture;

use gpui::{Pixels, Point, size};

use super::*;
use crate::{
    editor::TestPaint,
    rendering::{render_math, render_mermaid},
};

const SIZES: [&str; 2] = ["small", "long"];
const CONTROL: &str = "Control paragraph.";
const CODE_ENTRY: &str = "Code entry\n\n";
const CODE_EXIT: &str = "Leave code here.";
const INITIAL_FORMULA: &str = "x^2";
const UPDATED_FORMULA: &str = r"\sum_{i=1}^{12} i^2 + x^2";
const INVALID_FORMULA: &str = r"\frac{1}{";
const REPAIRED_FORMULA: &str = r"\frac{1}{2}";

fn document(size: &str, variant: &str) -> String {
    fixture::document(size, variant).expect("valid block editing fixture")
}

fn open_fixture<'a>(
    app: &'a mut TestAppContext,
    fixture: &Fixture,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = app.add_window_view(Shell::new);
    cx.simulate_resize(size(px(1040.), px(720.)));
    cx.update(|_, cx| {
        editor::bind_keys(cx);
        shell.read(cx).hotkeys.bindings.clone().bind(cx);
    });
    fixture.open(cx, &shell);
    click_tool(cx, "workspace-file-0");
    (shell, cx)
}

fn current(cx: &mut VisualTestContext, shell: &Entity<Shell>) -> Entity<Editor> {
    cx.update(|_, cx| shell.read(cx).current().unwrap().editor.clone())
}

fn click_caret(cx: &mut VisualTestContext, editor: &Entity<Editor>, offset: usize) {
    let location = cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let offset = editor.source()[..offset].encode_utf16().count();
            editor
                .bounds_for_range(offset..offset, Bounds::default(), window, cx)
                .unwrap()
                .center()
        })
    });
    cx.simulate_click(location, Modifiers::none());
}

fn assert_source_frame(cx: &mut VisualTestContext, editor: &Entity<Editor>, visible: bool) {
    cx.update(|_, cx| assert_eq!(editor.read(cx).test_source_frame_is_visible(), visible));
}

fn reopen(cx: &mut VisualTestContext, shell: &Entity<Shell>, expected: &str) -> Entity<Editor> {
    cx.simulate_keystrokes("secondary-w");
    cx.run_until_parked();
    cx.update(|_, cx| assert!(shell.read(cx).current().is_none()));
    click_tool(cx, "workspace-file-0");
    let editor = current(cx, shell);
    cx.update(|_, cx| assert_eq!(editor.read(cx).source(), expected));
    editor
}

#[gpui::test]
fn refreshing_code_completion_closes_on_escape_blur_tab_switch_or_composition(
    app: &mut TestAppContext,
) {
    use std::time::Duration;

    for dismissal in ["escape", "blur", "tab", "ime"] {
        let fixture = Fixture::new();
        let note = fixture.document("note.md", "");
        let other = fixture.document("other.md", "Other tab.");
        let (shell, cx) = open_fixture(app, &fixture);
        start(cx, &shell, Intent::Open(other));
        click_tool(cx, "workspace-file-0");
        let editor = current(cx, &shell);
        let clock = cx.update(|window, cx| {
            window.activate_window();
            cx.background_executor().clone()
        });
        cx.simulate_input("```");
        cx.simulate_keystrokes("left");
        cx.simulate_input("html");
        cx.simulate_keystrokes("right");
        cx.simulate_input("<in");
        cx.simulate_keystrokes("ctrl-space");
        clock.advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert_eq!(
                editor.read(cx).test_source_completion_disabled(),
                Some(false)
            )
        });
        cx.simulate_input("p");
        cx.update(|_, cx| {
            assert_eq!(
                editor.read(cx).test_source_completion_disabled(),
                Some(true)
            )
        });

        let typed = "```html\n<inp\n```";
        match dismissal {
            "escape" => cx.simulate_keystrokes("escape"),
            "blur" => cx.update(|window, _| window.blur()),
            "tab" => {
                cx.simulate_keystrokes("ctrl-tab");
                assert_ne!(current(cx, &shell), editor);
            }
            "ime" => cx.update(|window, cx| {
                editor.update(cx, |editor, cx| {
                    editor.replace_and_mark_text_in_range(None, "中", None, window, cx);
                    assert!(editor.is_composing());
                });
            }),
            _ => unreachable!(),
        }
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert_eq!(
                editor.read(cx).test_source_completion_disabled(),
                None,
                "{dismissal}"
            )
        });
        clock.advance_clock(Duration::from_millis(150));
        if dismissal == "tab" {
            cx.simulate_keystrokes("ctrl-shift-tab");
            assert_eq!(current(cx, &shell), editor);
        } else if dismissal == "blur" {
            cx.update(|window, cx| editor.focus_handle(cx).focus(window));
        }
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert_eq!(
                editor.read(cx).test_source_completion_disabled(),
                None,
                "{dismissal}"
            )
        });
        let expected = if dismissal == "ime" {
            "```html\n<inp中\n```"
        } else {
            typed
        };
        cx.update(|_, cx| assert_eq!(editor.read(cx).source(), expected));
        assert!(fs::read(note).unwrap().is_empty());
    }
}

#[gpui::test]
fn block_editing_control_paragraph_accepts_continuous_input(app: &mut TestAppContext) {
    for size in SIZES {
        let fixture = Fixture::new();
        let original = document(size, "start");
        let path = fixture.document("note.md", &original);
        let (shell, cx) = open_fixture(app, &fixture);
        let editor = current(cx, &shell);
        let end = original.find(CONTROL).unwrap() + CONTROL.len();
        click_caret(cx, &editor, end);
        cx.simulate_input(" 12345678901234567890x");
        cx.simulate_keystrokes("backspace");
        let mut expected = original.clone();
        expected.insert_str(end, " 12345678901234567890");
        cx.update(|_, cx| {
            let editor = editor.read(cx);
            assert_eq!(editor.source(), expected);
            assert!(matches!(
                editor.test_painted_item(end - CONTROL.len()).1,
                TestPaint::Text("Control paragraph. 12345678901234567890")
            ));
        });
        assert_eq!(fs::read(&path).unwrap(), original.as_bytes());
    }
}

fn assert_code_preview(cx: &mut VisualTestContext, editor: &Entity<Editor>, block: usize) {
    cx.update(|_, cx| {
        let editor = editor.read(cx);
        assert!(!editor.test_source_frame_is_visible());
        assert!(matches!(
            editor.test_painted_item(block).1,
            TestPaint::Block
        ));
    });
}

#[gpui::test]
fn block_editing_saves_a_code_draft_and_reopens_the_preview(app: &mut TestAppContext) {
    for size in SIZES {
        let fixture = Fixture::new();
        let original = document(size, "start");
        let expected = document(size, "code");
        let path = fixture.document("note.md", &original);
        let (shell, cx) = open_fixture(app, &fixture);
        let editor = current(cx, &shell);
        let entry = original.find(CODE_ENTRY).unwrap() + CODE_ENTRY.len();
        click_caret(cx, &editor, entry - 2);
        cx.simulate_keystrokes("right right");
        assert_eq!(selection(cx, &editor), entry..entry);
        cx.simulate_input("```");
        assert_eq!(
            selection(cx, &editor),
            entry + 4..entry + 4,
            "{size} fixture"
        );
        assert_source_frame(cx, &editor, true);

        cx.simulate_input("let result = 123456789;");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("    return result + 2;x");
        cx.simulate_keystrokes("backspace");
        assert_eq!(fs::read(&path).unwrap(), original.as_bytes());
        cx.simulate_keystrokes("secondary-s");
        cx.run_until_parked();
        assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
        assert_source_frame(cx, &editor, true);

        click_caret(cx, &editor, expected.find(CODE_EXIT).unwrap());
        assert_code_preview(cx, &editor, entry);
        let reopened = reopen(cx, &shell, &expected);
        assert_code_preview(cx, &reopened, entry);
    }
}

#[gpui::test]
fn block_editing_exits_an_end_of_file_code_draft_with_enter(app: &mut TestAppContext) {
    let fixture = Fixture::new();
    let path = fixture.document("note.md", "");
    let (shell, cx) = open_fixture(app, &fixture);
    let editor = current(cx, &shell);
    cx.simulate_input("```");
    cx.simulate_input("let x = 1;");
    cx.simulate_keystrokes("enter");
    let draft = "```\nlet x = 1;\n\n```";
    cx.update(|_, cx| assert_eq!(editor.read(cx).source(), draft));
    let draft_selection = selection(cx, &editor);
    assert_source_frame(cx, &editor, true);

    cx.simulate_keystrokes("enter");
    assert_code_preview(cx, &editor, 0);
    cx.simulate_keystrokes("secondary-z");
    cx.update(|_, cx| assert_eq!(editor.read(cx).source(), draft));
    assert_eq!(selection(cx, &editor), draft_selection);
    assert_source_frame(cx, &editor, true);
    cx.simulate_keystrokes("secondary-shift-z");
    assert_code_preview(cx, &editor, 0);
    cx.simulate_input("下一步");
    let expected = "```\nlet x = 1;\n```\n\n下一步";
    cx.update(|_, cx| assert_eq!(editor.read(cx).source(), expected));
    assert_eq!(fs::read(&path).unwrap(), b"");

    cx.simulate_keystrokes("secondary-s");
    cx.run_until_parked();
    assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
    let reopened = reopen(cx, &shell, expected);
    assert_code_preview(cx, &reopened, 0);
}

fn change_preview_source(
    cx: &mut VisualTestContext,
    editor: &Entity<Editor>,
    offset: usize,
    body: &str,
) {
    let point = cx.update(|_, cx| editor.read(cx).test_painted_item(offset).0);
    cx.simulate_click(point, Modifiers::none());
    assert_source_frame(cx, editor, true);
    cx.simulate_keystrokes("secondary-a");
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.replace_text_in_range(None, body, window, cx)
        });
    });
}

#[gpui::test]
fn block_editing_escape_previews_front_matter_in_a_standard_window(app: &mut TestAppContext) {
    let fixture = Fixture::new();
    let original = "---\r\ntitle: Draft\r\n---\r\n\r\n正文";
    let draft = original.replace("title: Draft", "title: 測試");
    let path = fixture.document("note.md", original);
    let (shell, cx) = open_fixture(app, &fixture);
    let editor = current(cx, &shell);
    change_preview_source(cx, &editor, 0, "title: 測試");
    cx.update(|_, cx| assert_eq!(editor.read(cx).source(), draft));
    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| {
        let editor = editor.read(cx);
        assert!(
            !editor.test_source_frame_is_visible(),
            "Esc left front matter source open at 1040×720"
        );
        assert!(editor.focus_handle(cx).is_focused(window));
        assert_eq!(editor.source(), draft);
        assert!(matches!(editor.test_painted_item(0).1, TestPaint::Text(text) if text.contains("title: 測試")));
    });
    let caret = selection(cx, &editor);
    let closing_end = draft[..draft.rfind("---").unwrap() + 3]
        .encode_utf16()
        .count();
    let prose_start = draft[..draft.find("正文").unwrap()].encode_utf16().count();
    assert!(caret.is_empty());
    assert!(
        (closing_end..=prose_start).contains(&caret.start),
        "{caret:?}"
    );
    assert_eq!(fs::read(&path).unwrap(), original.as_bytes());
    cx.simulate_keystrokes("secondary-s");
    cx.run_until_parked();
    assert_eq!(fs::read(&path).unwrap(), draft.as_bytes());
    let reopened = reopen(cx, &shell, &draft);
    cx.update(|_, cx| {
        assert!(matches!(reopened.read(cx).test_painted_item(0).1,
            TestPaint::Text(text) if text.contains("title: 測試")));
    });
}

#[gpui::test]
fn block_editing_escape_previews_mermaid_in_a_narrow_window(app: &mut TestAppContext) {
    let fixture = Fixture::new();
    let before = "flowchart LR\nA[Start] --> B[End]";
    let after = "flowchart LR\nA[Ready] --> B[Done]";
    let original = format!("# Note\n\n```mermaid\n{before}\n```");
    let offset = original.find("```mermaid").unwrap();
    let path = fixture.document("note.md", &original);
    let (shell, cx) = open_fixture(app, &fixture);
    cx.simulate_resize(size(px(560.), px(360.)));
    let editor = current(cx, &shell);
    let invalid = "not a flowchart";
    change_preview_source(cx, &editor, offset, invalid);
    let invalid_draft = original.replace(before, invalid);
    cx.update(|_, cx| assert_eq!(editor.read(cx).source(), invalid_draft));
    cx.simulate_keystrokes("escape");
    cx.update(|_, cx| {
        let editor = editor.read(cx);
        assert!(
            !editor.test_source_frame_is_visible(),
            "Esc left Mermaid source open at 560×360"
        );
        assert_eq!(editor.source(), invalid_draft);
        assert!(matches!(
            editor.test_painted_item(offset).1,
            TestPaint::Text("Invalid Mermaid — click to edit")
        ));
    });

    change_preview_source(cx, &editor, offset, after);
    cx.simulate_keystrokes("escape");
    let draft = original.replace(before, after);
    cx.update(|window, cx| {
        let editor = editor.read(cx);
        assert!(editor.focus_handle(cx).is_focused(window));
        assert_eq!(editor.source(), draft);
        let TestPaint::Graphic(image) = editor.test_painted_item(offset).1 else {
            panic!("expected the updated flowchart");
        };
        let raster = render_mermaid(after, window.scale_factor()).unwrap();
        assert_eq!(image.as_bytes(0).unwrap(), raster.bgra);
    });
    assert_eq!(selection(cx, &editor), draft.len()..draft.len());
    assert_eq!(fs::read(&path).unwrap(), original.as_bytes());
    cx.simulate_keystrokes("enter");
    cx.simulate_input("下一步");
    let expected = format!("{draft}\n下一步");
    cx.simulate_keystrokes("secondary-s");
    cx.run_until_parked();
    assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
    let reopened = reopen(cx, &shell, &expected);
    cx.update(|_, cx| {
        assert!(matches!(
            reopened.read(cx).test_painted_item(offset).1,
            TestPaint::Graphic(_)
        ))
    });
}

fn escape_inline_formula(app: &mut TestAppContext, width: f32, height: f32, suffix: &str) {
    let fixture = Fixture::new();
    let prefix = "# 筆記\r\n\r\n示例：";
    let original = format!("{prefix}${INITIAL_FORMULA}${suffix}");
    let path = fixture.document("note.md", &original);
    let (shell, cx) = open_fixture(app, &fixture);
    cx.simulate_resize(size(px(width), px(height)));
    let editor = current(cx, &shell);
    let offset = prefix.len();

    change_preview_source(cx, &editor, offset, INVALID_FORMULA);
    let invalid = format!("{prefix}${INVALID_FORMULA}${suffix}");
    cx.update(|_, cx| assert_eq!(editor.read(cx).source(), invalid));
    cx.simulate_keystrokes("escape");
    cx.update(|_, cx| {
        let editor = editor.read(cx);
        assert!(
            !editor.test_source_frame_is_visible(),
            "Esc left inline formula source open at {width}×{height}"
        );
        assert_eq!(editor.source(), invalid);
        assert!(matches!(
            editor.test_painted_item(offset).1,
            TestPaint::Text("Invalid formula — click to edit")
        ));
    });

    change_preview_source(cx, &editor, offset, REPAIRED_FORMULA);
    let draft = format!("{prefix}${REPAIRED_FORMULA}${suffix}");
    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| {
        let editor = editor.read(cx);
        assert!(editor.focus_handle(cx).is_focused(window));
        assert_eq!(editor.source(), draft);
    });
    assert_inline_formula_preview(cx, &editor, offset);
    let caret = draft[..draft.len() - suffix.len()].encode_utf16().count();
    assert_eq!(selection(cx, &editor), caret..caret);
    assert_eq!(fs::read(&path).unwrap(), original.as_bytes());

    cx.simulate_input("後續文字");
    let expected = format!("{prefix}${REPAIRED_FORMULA}$後續文字{suffix}");
    cx.update(|_, cx| assert_eq!(editor.read(cx).source(), expected));
    assert_inline_formula_preview(cx, &editor, offset);
    cx.simulate_keystrokes("secondary-s");
    cx.run_until_parked();
    assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
    let reopened = reopen(cx, &shell, &expected);
    assert_inline_formula_preview(cx, &reopened, offset);
    if let Some(second) = expected.find("$z$") {
        cx.update(|_, cx| {
            assert!(matches!(
                reopened.read(cx).test_painted_item(second).1,
                TestPaint::Graphic(_)
            ));
        });
    }
}

fn assert_inline_formula_preview(
    cx: &mut VisualTestContext,
    editor: &Entity<Editor>,
    offset: usize,
) {
    cx.update(|window, cx| {
        let editor = editor.read(cx);
        assert!(!editor.test_source_frame_is_visible());
        let TestPaint::Graphic(image) = editor.test_painted_item(offset).1 else {
            panic!("expected a rendered inline formula");
        };
        let raster = render_math(REPAIRED_FORMULA, false, window.scale_factor()).unwrap();
        assert_eq!(image.as_bytes(0).unwrap(), raster.bgra);
    });
}

#[gpui::test]
fn block_editing_escape_previews_inline_math_before_another_formula(app: &mut TestAppContext) {
    escape_inline_formula(app, 1040., 720., " 和 $z$。\r\n");
}

#[gpui::test]
fn block_editing_escape_previews_inline_math_at_the_end(app: &mut TestAppContext) {
    escape_inline_formula(app, 560., 360., "");
}

fn assert_formula_preview(
    cx: &mut VisualTestContext,
    editor: &Entity<Editor>,
    offset: usize,
    body: &str,
) -> Point<Pixels> {
    cx.update(|window, cx| {
        let editor = editor.read(cx);
        assert!(!editor.test_source_frame_is_visible());
        let (center, paint) = editor.test_painted_item(offset);
        let TestPaint::Graphic(image) = paint else {
            panic!("expected a rendered display formula");
        };
        let raster = render_math(&format!("\n{body}\n"), true, window.scale_factor()).unwrap();
        assert_eq!(image.as_bytes(0).unwrap(), raster.bgra);
        center
    })
}

fn change_formula(cx: &mut VisualTestContext, point: Point<Pixels>, body: &str) {
    cx.simulate_click(point, Modifiers::none());
    cx.simulate_keystrokes("secondary-a enter");
    cx.simulate_input(body);
    cx.simulate_keystrokes("enter");
}

fn escape_formula_at_end(app: &mut TestAppContext, width: f32, height: f32) {
    let fixture = Fixture::new();
    let original = "# Note\n\n$$\nx^2\n$$";
    let formula = original.find("$$").unwrap();
    let path = fixture.document("note.md", original);
    let (shell, cx) = open_fixture(app, &fixture);
    cx.simulate_resize(size(px(width), px(height)));
    let editor = current(cx, &shell);
    let preview = assert_formula_preview(cx, &editor, formula, INITIAL_FORMULA);
    change_formula(cx, preview, REPAIRED_FORMULA);
    assert_source_frame(cx, &editor, true);
    let draft = original.replace(INITIAL_FORMULA, REPAIRED_FORMULA);
    cx.update(|_, cx| assert_eq!(editor.read(cx).source(), draft));

    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| {
        let editor = editor.read(cx);
        assert!(
            !editor.test_source_frame_is_visible(),
            "Esc left the source frame open at {width}×{height}"
        );
        assert_eq!(editor.source(), draft);
        assert!(editor.focus_handle(cx).is_focused(window));
    });
    assert_formula_preview(cx, &editor, formula, REPAIRED_FORMULA);
    assert_eq!(selection(cx, &editor), draft.len()..draft.len());
    assert_eq!(fs::read(&path).unwrap(), original.as_bytes());

    cx.simulate_keystrokes("enter");
    cx.simulate_input("下一步");
    let expected = format!("{draft}\n下一步");
    cx.update(|_, cx| assert_eq!(editor.read(cx).source(), expected));
    assert_formula_preview(cx, &editor, formula, REPAIRED_FORMULA);
    cx.simulate_keystrokes("secondary-s");
    cx.run_until_parked();
    assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
    let reopened = reopen(cx, &shell, &expected);
    assert_formula_preview(cx, &reopened, formula, REPAIRED_FORMULA);
}

#[gpui::test]
fn block_editing_escapes_a_formula_at_end_in_a_standard_window(app: &mut TestAppContext) {
    escape_formula_at_end(app, 1040., 720.);
}

#[gpui::test]
fn block_editing_escapes_a_formula_at_end_in_a_narrow_window(app: &mut TestAppContext) {
    escape_formula_at_end(app, 560., 360.);
}

#[gpui::test]
fn block_editing_escape_closes_more_tools_before_the_formula(app: &mut TestAppContext) {
    let fixture = Fixture::new();
    let original = "# Note\n\n$$\nx^2\n$$";
    let offset = original.find("$$").unwrap();
    fixture.document("note.md", original);
    let (shell, cx) = open_fixture(app, &fixture);
    let editor = current(cx, &shell);
    let preview = assert_formula_preview(cx, &editor, offset, INITIAL_FORMULA);
    click_tool(cx, "More tools");
    change_formula(cx, preview, REPAIRED_FORMULA);
    cx.update(|_, cx| {
        assert!(
            editor.read(cx).test_source_frame_is_visible(),
            "formula did not open for editing"
        );
    });
    assert!(cx.debug_bounds("Fewer tools").is_some());

    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("More tools").is_some());
    cx.update(|_, cx| {
        assert!(
            editor.read(cx).test_source_frame_is_visible(),
            "Esc closed both More tools and the formula"
        );
    });
    cx.simulate_keystrokes("escape");
    assert_formula_preview(cx, &editor, offset, REPAIRED_FORMULA);
    cx.update(|_, cx| {
        assert_eq!(
            editor.read(cx).source(),
            original.replace(INITIAL_FORMULA, REPAIRED_FORMULA)
        )
    });
}

#[gpui::test]
fn block_editing_repairs_a_formula_and_reopens_the_updated_preview(app: &mut TestAppContext) {
    for size in SIZES {
        let fixture = Fixture::new();
        let original = document(size, "start");
        let expected = document(size, "latex");
        let path = fixture.document("note.md", &original);
        let (shell, cx) = open_fixture(app, &fixture);
        let editor = current(cx, &shell);
        let offset = original.find("$$\n").unwrap();
        let preview = assert_formula_preview(cx, &editor, offset, INITIAL_FORMULA);

        change_formula(cx, preview, UPDATED_FORMULA);
        assert_source_frame(cx, &editor, true);
        let updated = original.replacen(INITIAL_FORMULA, UPDATED_FORMULA, 1);
        cx.simulate_keystrokes("escape");
        cx.update(|_, cx| assert_eq!(editor.read(cx).source(), updated));
        let preview = assert_formula_preview(cx, &editor, offset, UPDATED_FORMULA);

        change_formula(cx, preview, INVALID_FORMULA);
        let invalid = original.replacen(INITIAL_FORMULA, INVALID_FORMULA, 1);
        cx.simulate_keystrokes("escape");
        assert_source_frame(cx, &editor, false);
        let error = cx.update(|_, cx| {
            let editor = editor.read(cx);
            assert_eq!(editor.source(), invalid);
            let (center, paint) = editor.test_painted_item(offset);
            assert!(matches!(
                paint,
                TestPaint::Text("Invalid formula — click to edit")
            ));
            center
        });

        change_formula(cx, error, REPAIRED_FORMULA);
        assert_source_frame(cx, &editor, true);
        cx.simulate_keystrokes("escape");
        assert_formula_preview(cx, &editor, offset, REPAIRED_FORMULA);
        assert_eq!(fs::read(&path).unwrap(), original.as_bytes());
        cx.simulate_keystrokes("secondary-s");
        cx.run_until_parked();
        assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
        let reopened = reopen(cx, &shell, &expected);
        assert_formula_preview(cx, &reopened, offset, REPAIRED_FORMULA);
    }
}
