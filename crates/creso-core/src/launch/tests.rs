use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::{ChatLink, LaunchActivation, LaunchRequest};

fn request(args: &[&str]) -> Vec<PathBuf> {
    LaunchRequest::from_args(args.iter().map(OsString::from), Path::new("/work/dir")).paths
}

fn paths(list: &[&str]) -> Vec<PathBuf> {
    list.iter().map(PathBuf::from).collect()
}

#[test]
fn a_plain_start_asks_for_nothing() {
    assert_eq!(request(&[]), paths(&[]));
    assert_eq!(request(&["", "--"]), paths(&[]));
}

#[test]
fn an_argument_names_a_chat() {
    let link = ChatLink {
        project: "ssh://dev/srv/app".into(),
        chat_id: String::from("chat-1"),
    };
    let named = |args: &[&str]| {
        LaunchRequest::from_args(args.iter().map(OsString::from), Path::new("/")).chat
    };
    assert_eq!(named(&["/a", &link.argument()]), Some(link.clone()));
    assert_eq!(named(&["--", &link.argument()]), None, "a path");
    assert_eq!(named(&["--chat=nonsense", "--other"]), None);
}

#[test]
fn paths_become_absolute_and_keep_their_order() {
    assert_eq!(
        request(&["/etc/hosts", "src/main.rs", ".", "../other", "./a/../b"]),
        paths(&[
            "/etc/hosts",
            "/work/dir/src/main.rs",
            "/work/dir",
            "/work/other",
            "/work/dir/b",
        ])
    );
    // `..` above the root stays at the root.
    assert_eq!(request(&["../../../../x"]), paths(&["/x"]));
}

#[test]
fn file_uris_are_decoded_and_other_uris_stay_paths() {
    assert_eq!(
        request(&["file:///home/u/a%20b.txt", "file://example.com/x"]),
        paths(&["/home/u/a b.txt"])
    );
}

#[test]
fn options_are_skipped_until_the_separator() {
    assert_eq!(
        request(&["--new-window", "-n", "a.txt", "--", "-odd-name", "--"]),
        paths(&["/work/dir/a.txt", "/work/dir/-odd-name", "/work/dir/--"])
    );
}

#[test]
fn the_same_path_is_opened_once() {
    assert_eq!(
        request(&["a.txt", "./a.txt", "/work/dir/a.txt", "b.txt"]),
        paths(&["/work/dir/a.txt", "/work/dir/b.txt"])
    );
}

fn from_urls(urls: &[&str]) -> Vec<PathBuf> {
    LaunchRequest::from_urls(urls).paths
}

#[test]
fn finder_urls_become_paths() {
    assert_eq!(
        from_urls(&[
            "file:///Users/u/My%20Notes.md",
            "file:///Users/u/project/",
            "file:///Users/u/project",
            "https://example.com/x",
        ]),
        paths(&["/Users/u/My Notes.md", "/Users/u/project"])
    );
}

fn command_paths(urls: &[&str], expected: &[&str]) {
    let drive = if cfg!(windows) { "C:" } else { "" };
    let urls: Vec<_> = urls
        .iter()
        .map(|url| {
            url.replace("@DRIVE@", drive)
                .replace("@URI_DRIVE@", if cfg!(windows) { "/C:" } else { "" })
        })
        .collect();
    let expected: Vec<_> = expected
        .iter()
        .map(|path| PathBuf::from(format!("{drive}{path}")))
        .collect();
    assert_eq!(LaunchRequest::from_urls(&urls).paths, expected);
}

#[test]
fn the_command_url_is_read_like_a_command_line() {
    // `cresoedit . "a b.txt" -n -- -x ../other ""` run in `/work/dir`.
    let url = "cresoedit://open?cwd=@DRIVE@%2f%77%6f%72%6b%2fdir&arg=%2e&arg=a%20b.txt&arg=-n\
               &arg=--&arg=-x&arg=..%2Fother&arg=";
    command_paths(
        &[url],
        &[
            "/work/dir",
            "/work/dir/a b.txt",
            "/work/dir/-x",
            "/work/other",
        ],
    );
}

#[test]
fn the_command_url_without_arguments_asks_for_nothing() {
    assert_eq!(from_urls(&["cresoedit://open?cwd=%2Fwork"]), paths(&[]));
}

#[test]
fn a_command_url_needs_an_absolute_folder() {
    assert_eq!(from_urls(&["cresoedit://open?arg=a.txt"]), paths(&[]));
    command_paths(&["cresoedit://open?cwd=work&arg=a.txt"], &[]);
    command_paths(
        &["cresoedit://open?cwd=@DRIVE@/w&arg=a.txt&unknown=1"],
        &["/w/a.txt"],
    );
}

#[test]
fn urls_of_one_hand_over_open_each_path_once() {
    command_paths(
        &[
            "cresoedit://open?cwd=@DRIVE@/w&arg=a.txt&arg=b.txt",
            "file://@URI_DRIVE@/w/a.txt",
        ],
        &["/w/a.txt", "/w/b.txt"],
    );
}

#[test]
fn activation_tokens_are_read_from_the_environment() {
    let tokens = LaunchActivation::from_env(|name| match name {
        LaunchActivation::XDG_ACTIVATION_TOKEN => Some(OsString::from("gnome-shell/Files/7")),
        LaunchActivation::DESKTOP_STARTUP_ID => Some(OsString::from("host-1_TIME42")),
        _ => None,
    });
    assert_eq!(
        tokens.xdg_activation_token.as_deref(),
        Some("gnome-shell/Files/7")
    );
    assert_eq!(tokens.desktop_startup_id.as_deref(), Some("host-1_TIME42"));
    assert!(!tokens.is_empty());
}

#[cfg(unix)]
#[test]
fn empty_or_unusable_activation_tokens_count_as_missing() {
    use std::os::unix::ffi::OsStringExt;

    assert!(LaunchActivation::from_env(|_| None).is_empty());
    assert!(LaunchActivation::from_env(|_| Some(OsString::new())).is_empty());
    assert!(LaunchActivation::from_env(|_| Some(OsString::from_vec(vec![0xff]))).is_empty());
    assert!(LaunchActivation::from_env(|_| Some(OsString::from("a\0b"))).is_empty());
}

#[cfg(windows)]
#[test]
fn windows_paths_with_spaces_and_unicode_become_absolute() {
    let cwd = Path::new(r"C:\Users\Jörg Müller\Mein Projekt");
    let parse =
        |args: &[&str]| LaunchRequest::from_args(args.iter().map(OsString::from), cwd).paths;
    assert_eq!(
        parse(&[
            r"notes with spaces.md",
            r"..\Другой проект",
            r"D:\日本語 フォルダ\main.rs",
            r"\\server\share\Ordner mit Leerzeichen",
            r"\\?\C:\very long\ß.txt",
            "file:///C:/Users/J%C3%B6rg%20M%C3%BCller/a%20b.txt",
            r".\emoji 🦀\read me.txt",
        ]),
        paths(&[
            r"C:\Users\Jörg Müller\Mein Projekt\notes with spaces.md",
            r"C:\Users\Jörg Müller\Другой проект",
            r"D:\日本語 フォルダ\main.rs",
            r"\\server\share\Ordner mit Leerzeichen",
            r"\\?\C:\very long\ß.txt",
            r"C:\Users\Jörg Müller\a b.txt",
            r"C:\Users\Jörg Müller\Mein Projekt\emoji 🦀\read me.txt",
        ])
    );
    for path in parse(&[
        r"\top level\a b.txt",
        r"c:sub dir\x.txt",
        r"D:sub dir\x.txt",
    ]) {
        assert!(path.is_absolute(), "{}", path.display());
    }
    assert_eq!(
        parse(&[
            r"\top level\a b.txt",
            r"c:sub dir\x.txt",
            r"D:sub dir\x.txt"
        ]),
        paths(&[
            r"C:\top level\a b.txt",
            r"C:\Users\Jörg Müller\Mein Projekt\sub dir\x.txt",
            r"D:\sub dir\x.txt",
        ])
    );
}

#[test]
fn a_quote_windows_left_at_the_end_becomes_the_backslash_again() {
    for (arg, expected) in [
        ("C:\"", r"C:\"),
        ("C:\\my dir\"", r"C:\my dir\"),
        (r"C:\my dir", r"C:\my dir"),
        ("", ""),
    ] {
        assert_eq!(super::with_final_backslash(arg.into()), expected);
    }
    #[cfg(windows)]
    assert_eq!(request(&["C:\""]), paths(&[r"C:\"]));
}
