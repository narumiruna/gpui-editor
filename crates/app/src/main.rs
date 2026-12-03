use std::{env, path::Path, process::ExitCode};

const USAGE: &str = "Usage: gpui-editor [[--] PATH]\n\
    Launch the desktop app and open one file or folder.\n\
    With no path, restore the last workspace if available.\n\
    Use -- before a path that starts with '-'. Use --help to show this help.";

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let first = args.next();
    let literal = first.as_deref().is_some_and(|arg| arg == "--");
    let path = if literal { args.next() } else { first };
    if args.next().is_some() || (literal && path.is_none()) {
        return usage_error();
    }
    match path.as_deref() {
        None => launch(None),
        Some(arg) if !literal && (arg == "--help" || arg == "-h") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some(arg) if arg.is_empty() || (!literal && arg.as_encoded_bytes().starts_with(b"-")) => {
            usage_error()
        }
        Some(arg) => launch(Some(Path::new(arg))),
    }
}

fn usage_error() -> ExitCode {
    eprintln!("Invalid arguments.\n{USAGE}");
    ExitCode::from(2)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn launch(path: Option<&Path>) -> ExitCode {
    if let Some(path) = path {
        if let Err(error) = gpui_editor::app::run_from_path(path) {
            eprintln!("Could not open {path:?}: {error}");
            return ExitCode::FAILURE;
        }
    } else {
        gpui_editor::app::run();
    }
    ExitCode::SUCCESS
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn launch(_path: Option<&Path>) -> ExitCode {
    eprintln!("GPUI Editor requires macOS or Windows.");
    ExitCode::FAILURE
}
