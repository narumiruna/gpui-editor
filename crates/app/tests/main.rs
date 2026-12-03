use std::{
    fs,
    path::Path,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

fn cli(home: &Path, args: &[&str]) -> Output {
    let logs = tempfile::tempdir().unwrap();
    let stdout = logs.path().join("stdout");
    let stderr = logs.path().join("stderr");
    let mut child = Command::new(env!("CARGO_BIN_EXE_gpui-editor"))
        .args(args)
        .current_dir(home)
        .env("HOME", home)
        .env("CFFIXED_USER_HOME", home)
        .env("LOCALAPPDATA", home)
        .stdin(Stdio::null())
        .stdout(fs::File::create(&stdout).unwrap())
        .stderr(fs::File::create(&stderr).unwrap())
        .spawn()
        .expect("launch the built CLI");
    let deadline = Instant::now() + Duration::from_secs(15);
    let status = loop {
        if let Some(status) = child.try_wait().expect("read the CLI exit status") {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            child.wait().expect("reap the timed out CLI");
            panic!("CLI did not exit in time: {args:?}");
        }
        thread::sleep(Duration::from_millis(20));
    };
    Output {
        status,
        stdout: fs::read(stdout).unwrap(),
        stderr: fs::read(stderr).unwrap(),
    }
}

fn stderr(output: &Output) -> &str {
    std::str::from_utf8(&output.stderr).unwrap()
}

#[test]
fn help_explains_optional_paths_and_the_separator() {
    let fixture = tempfile::tempdir().unwrap();
    for help in ["--help", "-h"] {
        let output = cli(fixture.path(), &[help]);
        assert!(output.status.success());
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.contains("Usage: gpui-editor [[--] PATH]"));
        assert!(stdout.contains("file or folder"));
        assert!(stdout.contains("--help"));
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn malformed_arguments_report_usage() {
    let fixture = tempfile::tempdir().unwrap();
    for args in [
        vec!["one.md", "two.md"],
        vec!["--help", "extra"],
        vec!["--unknown"],
        vec!["-draft.md"],
        vec!["--"],
        vec!["--", "one.md", "two.md"],
        vec![""],
        vec!["--", ""],
    ] {
        let output = cli(fixture.path(), &args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(stderr(&output).contains("Usage: gpui-editor [[--] PATH]"));
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
#[test]
fn invalid_targets_stop_before_startup_without_changing_the_saved_session() {
    let fixture = tempfile::tempdir().unwrap();
    let state = if cfg!(target_os = "windows") {
        fixture.path().join("GPUI Editor")
    } else {
        fixture
            .path()
            .join("Library/Application Support/GPUI Editor")
    };
    fs::create_dir_all(&state).unwrap();
    let session = state.join("session.json");
    fs::write(&session, b"previous session").unwrap();
    fs::write(fixture.path().join("文字.md"), [0xff]).unwrap();
    fs::write(fixture.path().join("-draft.txt"), [0]).unwrap();
    let oversized = fixture.path().join("large.txt");
    fs::File::create(&oversized)
        .unwrap()
        .set_len(1024 * 1024 + 1)
        .unwrap();
    for (args, reason) in [
        (vec!["missing.md"], "missing.md"),
        (vec!["文字.md"], "UTF-8"),
        (vec!["--", "-draft.txt"], "not UTF-8 plain text"),
        (vec!["large.txt"], "1 MiB"),
    ] {
        let output = cli(fixture.path(), &args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let error = stderr(&output);
        assert!(error.contains("Could not open"), "{error}");
        assert!(error.contains(reason), "{error}");
        assert!(!error.contains("Usage:"), "{error}");
        assert_eq!(fs::read(&session).unwrap(), b"previous session");
    }
    assert_eq!(fs::read(fixture.path().join("文字.md")).unwrap(), [0xff]);
    assert_eq!(fs::read(fixture.path().join("-draft.txt")).unwrap(), [0]);
    assert!(!fixture.path().join("missing.md").exists());
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
#[test]
fn path_errors_escape_terminal_control_characters() {
    let fixture = tempfile::tempdir().unwrap();
    let output = cli(fixture.path(), &["missing\u{1b}[31m.md"]);
    assert_eq!(output.status.code(), Some(1));
    let error = stderr(&output);
    assert!(error.contains(r"missing\u{1b}[31m.md"), "{error:?}");
    assert!(!error.contains('\u{1b}'));
}

#[cfg(target_os = "macos")]
#[test]
fn a_device_is_not_read_as_a_document() {
    let fixture = tempfile::tempdir().unwrap();
    let output = cli(fixture.path(), &["/dev/null"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("not a regular file or folder"));
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[test]
fn reports_supported_desktop_platforms_without_treating_a_path_as_malformed() {
    let fixture = tempfile::tempdir().unwrap();
    for args in [vec![], vec!["."], vec!["--", "-draft.md"]] {
        let output = cli(fixture.path(), &args);
        assert_eq!(output.status.code(), Some(1));
        assert!(stderr(&output).contains("requires macOS or Windows"));
    }
}
