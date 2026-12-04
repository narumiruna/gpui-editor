use gpui::size;

use super::*;

fn open_note<'a>(
    app: &'a mut TestAppContext,
    fixture: &Fixture,
    width: f32,
    height: f32,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = app.add_window_view(Shell::new);
    cx.simulate_resize(size(px(width), px(height)));
    cx.update(|_, cx| {
        editor::bind_keys(cx);
        shell.read(cx).hotkeys.bindings.clone().bind(cx);
    });
    fixture.open(cx, &shell);
    click_tool(cx, "workspace-file-0");
    (shell, cx)
}

fn check_inline_shortcut(
    app: &mut TestAppContext,
    chord: &str,
    marker: &str,
    width: f32,
    height: f32,
) {
    let fixture = Fixture::new();
    let source = "原稿 é\r\n\r\nNext";
    let path = fixture.document("note.md", source);
    let expected = format!("{marker}原稿 é{marker}\r\n\r\n{marker}Next{marker}");
    let (shell, cx) = open_note(app, &fixture, width, height);
    cx.simulate_keystrokes("secondary-a");
    cx.simulate_keystrokes(chord);
    cx.update(|window, cx| {
        let shell = shell.read(cx);
        let tab = shell.current().unwrap();
        assert_eq!(
            tab.editor.read(cx).source(),
            expected,
            "{chord} at {width}×{height}"
        );
        assert!(tab.editor.focus_handle(cx).is_focused(window));
    });
    assert_eq!(fs::read(&path).unwrap(), source.as_bytes());
    cx.simulate_keystrokes("secondary-z");
    cx.update(|_, cx| {
        assert_eq!(
            shell.read(cx).current().unwrap().editor.read(cx).source(),
            source
        )
    });
    cx.simulate_keystrokes("secondary-shift-z secondary-s");
    cx.run_until_parked();
    assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
}

#[gpui::test]
fn prose_bold_shortcut_formats_without_the_toolbar_in_a_standard_window(app: &mut TestAppContext) {
    check_inline_shortcut(app, "secondary-b", "**", 1040., 720.);
}

#[gpui::test]
fn prose_italic_shortcut_formats_without_the_toolbar_in_a_narrow_window(app: &mut TestAppContext) {
    check_inline_shortcut(app, "secondary-i", "*", 560., 360.);
}

#[gpui::test]
fn assigned_hotkeys_take_precedence_over_inline_formatting(app: &mut TestAppContext) {
    for chord in ["secondary-b", "secondary-i"] {
        let fixture = Fixture::new();
        fixture.document("note.md", "Text");
        let (shell, cx) = open_note(app, &fixture, 1040., 720.);
        cx.update(|_, cx| {
            assert!(shell.read(cx).sidebar.visible);
            cx.bind_keys([KeyBinding::new(chord, ToggleSidebar, None)]);
        });
        cx.simulate_keystrokes("secondary-a");
        cx.simulate_keystrokes(chord);
        cx.update(|_, cx| {
            let shell = shell.read(cx);
            assert!(!shell.sidebar.visible, "assigned {chord} did not run");
            let tab = shell.current().unwrap();
            assert_eq!(tab.editor.read(cx).source(), "Text");
            assert!(!tab.dirty(cx));
        });
    }
}
