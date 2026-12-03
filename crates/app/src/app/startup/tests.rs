use gpui::{Entity, Focusable as _, TestAppContext, VisualTestContext};

use super::*;
use crate::app::Intent;

fn start_session(
    cx: &mut VisualTestContext,
    shell: &Entity<Shell>,
    initial: Option<InitialWorkspace>,
    record: Option<PathBuf>,
) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.start_session(initial, record, window, cx)
        });
    });
    cx.run_until_parked();
}

#[gpui::test]
fn explicit_file_takes_precedence_and_is_restored_after_normal_exit(app: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let previous_root = fixture.path().join("previous");
    let target_root = fixture.path().join("new workspace");
    for path in [&previous_root, &target_root] {
        fs::create_dir(path).unwrap();
    }
    let previous = Workspace::open(&previous_root).unwrap();
    let old_file = previous.root().join("old.md");
    let record = fixture.path().join("state/session.json");
    fs::write(&old_file, "previous document").unwrap();
    session::Session::capture(
        Some(&previous),
        std::iter::once(old_file.as_path()),
        Some(&old_file),
    )
    .write(&record)
    .unwrap();
    let previous_record = fs::read(&record).unwrap();

    let requested = target_root.join("-文件 note.md");
    let source = "# New document\r\n\r\n[Next](next.md)";
    fs::write(&requested, source).unwrap();
    let target = requested.canonicalize().unwrap();
    let other = target.parent().unwrap().join("next.md");
    fs::write(&other, "linked document").unwrap();
    let (shell, cx) = app.add_window_view(Shell::new);
    start_session(
        cx,
        &shell,
        Some(InitialWorkspace::open(&requested).unwrap()),
        Some(record.clone()),
    );
    cx.update(|window, cx| {
        let shell = shell.read(cx);
        assert!(!shell.restoring);
        assert_eq!(
            shell.workspace.as_ref().unwrap().root(),
            target.parent().unwrap()
        );
        assert_eq!(shell.tabs.len(), 1);
        let tab = shell.current().unwrap();
        assert_eq!(tab.path(), Some(target.as_path()));
        assert!(!tab.dirty(cx));
        assert_eq!(tab.editor.read(cx).source(), source);
        assert!(tab.editor.read(cx).is_markdown());
        assert!(tab.editor.focus_handle(cx).is_focused(window));
        assert!(shell.sidebar.contains(&target));
        assert!(shell.sidebar.contains(&other));
        assert_eq!(shell.sidebar.paths().0, std::slice::from_ref(&target));
    });
    assert_eq!(fs::read(&record).unwrap(), previous_record);
    assert_eq!(fs::read(&requested).unwrap(), source.as_bytes());

    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.start(Intent::Open(target.clone()), window, cx)
        })
    });
    cx.run_until_parked();
    cx.update(|_, cx| assert_eq!(shell.read(cx).tabs.len(), 1));
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.start(Intent::Exit, window, cx)));
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    cx.cx.read(|cx| assert!(cx.windows().is_empty()));

    let (shell, cx) = app.add_window_view(Shell::new);
    start_session(cx, &shell, None, Some(record));
    cx.update(|_, cx| {
        let shell = shell.read(cx);
        assert_eq!(shell.current().unwrap().path(), Some(target.as_path()));
        assert_eq!(shell.tabs.len(), 1);
        assert!(shell.sidebar.paths().0.is_empty());
    });
}

#[gpui::test]
fn explicit_folder_uses_only_the_tree_even_if_the_same_workspace_is_saved(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let directory = fixture.path().join("workspace");
    fs::create_dir(&directory).unwrap();
    let workspace = Workspace::open(&directory).unwrap();
    let note = workspace.root().join("note.md");
    let record = fixture.path().join("state/session.json");
    fs::write(&note, "saved tab").unwrap();
    session::Session::capture(
        Some(&workspace),
        std::iter::once(note.as_path()),
        Some(&note),
    )
    .write(&record)
    .unwrap();
    let original = fs::read(&record).unwrap();
    let (shell, cx) = cx.add_window_view(Shell::new);
    start_session(
        cx,
        &shell,
        Some(InitialWorkspace::open(&directory).unwrap()),
        Some(record.clone()),
    );
    cx.update(|_, cx| {
        let shell = shell.read(cx);
        assert_eq!(shell.workspace.as_ref(), Some(&workspace));
        assert!(shell.tabs.is_empty());
        assert!(shell.current().is_none());
        assert!(shell.sidebar.contains(&note));
        assert_eq!(shell.session_path.as_ref(), Some(&record));
    });
    assert_eq!(fs::read(record).unwrap(), original);
}

#[gpui::test]
fn a_relative_plain_text_path_opens_without_a_session_record(cx: &mut TestAppContext) {
    let current_dir = std::env::current_dir().unwrap();
    let fixture = tempfile::tempdir_in(&current_dir).unwrap();
    let relative = fixture
        .path()
        .strip_prefix(&current_dir)
        .unwrap()
        .join("script");
    fs::write(&relative, "# Literal\r\n").unwrap();
    let (shell, cx) = cx.add_window_view(Shell::new);
    start_session(
        cx,
        &shell,
        Some(InitialWorkspace::open(&relative).unwrap()),
        None,
    );
    cx.update(|_, cx| {
        let shell = shell.read(cx);
        let file = shell.current().unwrap();
        let expected = relative.canonicalize().unwrap();
        assert_eq!(file.path(), Some(expected.as_path()));
        assert!(!file.editor.read(cx).is_markdown());
        assert_eq!(file.editor.read(cx).source(), "# Literal\r\n");
        assert!(shell.session_path.is_none());
    });
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn a_readable_file_opens_even_if_its_parent_cannot_be_listed(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let fixture = tempfile::tempdir().unwrap();
    let directory = fixture.path().join("unlisted");
    fs::create_dir(&directory).unwrap();
    let file = directory.join("known.md");
    fs::write(&file, "# Readable").unwrap();
    let permissions = fs::metadata(&directory).unwrap().permissions();
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o100)).unwrap();
    let folder = InitialWorkspace::open(&directory);
    let initial = InitialWorkspace::open(&file);
    fs::set_permissions(&directory, permissions).unwrap();
    let initial = initial.unwrap();
    if let Err(error) = folder {
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(initial.tree.is_empty());
        let (shell, cx) = cx.add_window_view(Shell::new);
        start_session(cx, &shell, Some(initial), None);
        cx.update(|_, cx| {
            let shell = shell.read(cx);
            let editor = shell.current().unwrap().editor.read(cx);
            assert_eq!(editor.source(), "# Readable");
            assert!(
                shell
                    .error
                    .as_ref()
                    .unwrap()
                    .contains("Could not list folder")
            );
        });
    } else {
        // A privileged test account may still be able to list the folder.
        assert!(initial.warning.is_none());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn explicit_symlink_uses_the_canonical_target_and_its_parent() {
    use std::os::unix::fs::symlink;

    let fixture = tempfile::tempdir().unwrap();
    let directory = fixture.path().join("target");
    fs::create_dir(&directory).unwrap();
    let file = directory.join("original.md");
    fs::write(&file, "# Original").unwrap();
    let link = fixture.path().join("alias.txt");
    symlink(&file, &link).unwrap();

    let initial = InitialWorkspace::open(&link).unwrap();
    assert_eq!(initial.workspace.root(), directory.canonicalize().unwrap());
    assert_eq!(initial.documents.len(), 1);
    assert_eq!(initial.documents[0].path(), file.canonicalize().unwrap());
    assert_eq!(initial.selected, Some(0));
}
