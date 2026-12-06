use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::LaunchRequest;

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
