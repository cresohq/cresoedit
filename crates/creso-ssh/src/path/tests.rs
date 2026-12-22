use super::*;
use proptest::prelude::*;

#[test]
fn parses_and_encodes_remote_paths() {
    let path = encode("devbox", "/home/me/app/");
    assert_eq!(path, PathBuf::from("ssh://devbox/home/me/app"));
    let remote = RemotePath::parse(&path);
    assert_eq!(remote.as_ref().map(RemotePath::host), Some("devbox"));
    assert_eq!(remote.as_ref().map(RemotePath::path), Some("/home/me/app"));
    assert_eq!(display(&path), "devbox:/home/me/app");
    assert_eq!(encode("h", "/"), PathBuf::from("ssh://h/"));
    assert_eq!(
        RemotePath::parse(Path::new("ssh://h"))
            .as_ref()
            .map(RemotePath::path),
        Some("/")
    );
    assert_eq!(encode("h", "rel"), PathBuf::from("ssh://h/rel"));
}

#[test]
fn verbatim_prefixes_are_dropped_for_display() {
    assert_eq!(without_verbatim_prefix(r"\\?\C:\src\a.rs"), r"C:\src\a.rs");
    assert_eq!(without_verbatim_prefix(r"\\?\d:"), "d:");
    assert_eq!(
        without_verbatim_prefix(r"\\?\UNC\srv\share\x"),
        r"\\srv\share\x"
    );
    assert_eq!(
        without_verbatim_prefix(r"\\?\Volume{1}\x"),
        r"\\?\Volume{1}\x"
    );
    assert_eq!(without_verbatim_prefix(r"\\?\C:x"), r"\\?\C:x");
    assert_eq!(without_verbatim_prefix("/home/me/a.rs"), "/home/me/a.rs");
}

#[cfg(windows)]
#[test]
fn windows_display_hides_the_verbatim_prefix() {
    assert_eq!(display(Path::new(r"\\?\C:\src\a.rs")), r"C:\src\a.rs");
    assert_eq!(plain(Path::new(r"\\?\C:\src")), r"C:\src");
    assert_eq!(plain(Path::new("ssh://devbox/home")), "ssh://devbox/home");
}

#[test]
fn local_paths_are_not_remote() {
    for local in [
        "/home/me",
        "ssh:host",
        "ssh",
        "./ssh:/h",
        "ssh://-oProxy/x",
        "ssh:// h/x",
    ] {
        assert!(!is_remote(Path::new(local)), "{local}");
    }
    assert_eq!(display(Path::new("/tmp/a")), "/tmp/a");
}

#[test]
fn path_operations_keep_the_remote_form() {
    let root = encode("me@example.com", "/srv/app");
    let file = root.join("src").join("main.rs");
    assert!(file.starts_with(&root));
    assert_eq!(
        file.strip_prefix(&root).ok(),
        Some(Path::new("src/main.rs"))
    );
    assert_eq!(
        RemotePath::parse(&file).as_ref().map(RemotePath::path),
        Some("/srv/app/src/main.rs")
    );
    let parent = file.parent().map(Path::to_path_buf);
    assert_eq!(parent, Some(encode("me@example.com", "/srv/app/src")));
    // Component-wise normalization collapses `//`; the single-slash form still parses.
    let normalized: PathBuf = file.components().collect();
    assert_eq!(
        RemotePath::parse(&normalized)
            .as_ref()
            .map(|r| (r.host(), r.path())),
        Some(("me@example.com", "/srv/app/src/main.rs"))
    );
}

#[cfg(windows)]
#[test]
fn windows_join_cannot_turn_a_remote_root_into_a_local_path() {
    let path = Path::new(r"ssh:\devbox\src").join("main.rs");
    assert!(is_remote(&path));
    assert_eq!(display(&path), "devbox:/src/main.rs");
    assert!(!is_remote(Path::new(r"C:\src\main.rs")));
}

#[test]
fn links_of_a_host_open_on_that_host() {
    let dir = Path::new("ssh://devbox/srv/app");
    let open = |link: &str| linked(dir, Path::new(link)).map(|path| display(&path));
    for link in ["src/main.rs", "./src/main.rs", "docs/../src/main.rs"] {
        assert_eq!(open(link).as_deref(), Some("devbox:/srv/app/src/main.rs"));
    }
    assert_eq!(open("/etc/hosts").as_deref(), Some("devbox:/etc/hosts"));
    assert_eq!(open("ssh://other/a.rs").as_deref(), Some("other:/a.rs"));
    assert_eq!(linked(Path::new("/srv/app"), Path::new("a.rs")), None);
}

proptest! {
    #[test]
    fn encode_parse_round_trip(
        host in "[a-zA-Z0-9_.@:-]{1,20}".prop_filter("no leading dash", |h| !h.starts_with('-')),
        segments in proptest::collection::vec("[a-zA-Z0-9 ._-]{1,12}", 0..6),
    ) {
        let remote = format!("/{}", segments.join("/"));
        let path = encode(&host, &remote);
        let parsed = RemotePath::parse(&path);
        prop_assert_eq!(parsed.as_ref().map(RemotePath::host), Some(host.as_str()));
        let expected = if remote.len() > 1 { remote.trim_end_matches('/') } else { "/" };
        prop_assert_eq!(parsed.as_ref().map(RemotePath::path), Some(expected));
    }
}
