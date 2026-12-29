//! Reading the command line of `cresoedit`.

use std::ffi::OsString;

use super::{Command, help_text, parse, unknown_option_text, version_text};

fn run(args: &[&str]) -> Command {
    parse(args.iter().map(OsString::from))
}

#[test]
fn no_arguments_and_paths_start_the_editor() {
    assert_eq!(run(&[]), Command::Run);
    assert_eq!(run(&["src/main.rs", ".", "/tmp/a b"]), Command::Run);
    assert_eq!(run(&["file:///home/me/notes.md"]), Command::Run);
    assert_eq!(run(&[""]), Command::Run);
    assert_eq!(run(&["--chat=creso-chat:a:/app"]), Command::Run);
}

#[test]
fn help_and_version_in_short_and_long_form() {
    assert_eq!(run(&["--help"]), Command::Help);
    assert_eq!(run(&["-h"]), Command::Help);
    assert_eq!(run(&["--version"]), Command::Version);
    assert_eq!(run(&["-V"]), Command::Version);
    assert_eq!(run(&["notes.md", "--help"]), Command::Help);
}

#[test]
fn the_first_of_help_and_version_wins() {
    assert_eq!(run(&["--version", "--help"]), Command::Version);
    assert_eq!(run(&["-h", "-V"]), Command::Help);
}

#[test]
fn unknown_options_are_errors() {
    assert_eq!(run(&["--foo"]), Command::Unknown(String::from("--foo")));
    assert_eq!(run(&["-v"]), Command::Unknown(String::from("-v")));
    assert_eq!(run(&["-"]), Command::Unknown(String::from("-")));
    assert_eq!(
        run(&["--foo", "--help"]),
        Command::Unknown(String::from("--foo"))
    );
}

#[test]
fn everything_after_double_dash_is_a_path() {
    assert_eq!(run(&["--", "--help"]), Command::Run);
    assert_eq!(run(&["--", "-file.txt", "--version"]), Command::Run);
}

#[test]
fn macos_launch_arguments_are_skipped() {
    assert_eq!(run(&["-psn_0_12345"]), Command::Run);
    assert_eq!(run(&["-NSDocumentRevisionsDebugMode", "YES"]), Command::Run);
    assert_eq!(run(&["-AppleLanguages", "(de)", "notes.md"]), Command::Run);
    // The value of a default is skipped with it, even when it looks like an option.
    assert_eq!(run(&["-AppleLocale", "-x"]), Command::Run);
    assert_eq!(run(&["-NS"]), Command::Unknown(String::from("-NS")));
}

#[cfg(unix)]
#[test]
fn non_utf8_arguments_are_paths() {
    use std::os::unix::ffi::OsStringExt;
    let arg = OsString::from_vec(vec![b'-', 0xff]);
    assert_eq!(parse([arg]), Command::Run);
}

#[test]
fn texts_name_the_version_and_options() {
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(version_text(), format!("cresoedit {version}\n"));
    let help = help_text();
    for needle in [version, "Usage: cresoedit", "--help", "--version", "[PATH]"] {
        assert!(help.contains(needle), "{needle}");
    }
    let error = unknown_option_text("--foo\u{1b}[2J");
    assert!(error.contains("'--foo\\u{1b}[2J'"), "{error}");
    assert!(error.contains("cresoedit --help"));
}
