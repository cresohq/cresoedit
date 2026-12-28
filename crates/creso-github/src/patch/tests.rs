use std::fmt::Write as _;

use super::names::unquote;
use super::split_patch_by_file;

fn paths(diff: &str) -> Vec<String> {
    split_patch_by_file(diff)
        .into_iter()
        .map(|file| file.path)
        .collect()
}

#[test]
fn splits_files_and_keeps_their_hunks() {
    let diff = "diff --git a/src/a.rs b/src/a.rs\nindex 1..2 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1 +1 @@\n-a\n+b\ndiff --git a/old.txt b/old.txt\ndeleted file mode 100644\n--- a/old.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n";
    let files = split_patch_by_file(diff);
    assert_eq!(files.len(), 2);
    assert_eq!(files.first().map(|f| f.path.as_str()), Some("src/a.rs"));
    assert!(files.first().is_some_and(|f| f.patch.contains("+b\n")));
    assert_eq!(files.get(1).map(|f| f.path.as_str()), Some("old.txt"));
    assert!(files.get(1).is_some_and(|f| f.patch.ends_with("-x\n")));
}

#[test]
fn empty_diff_has_no_files() {
    assert_eq!(split_patch_by_file("").len(), 0);
}

/// Regression for #197: quoted non-ASCII names left the path empty.
#[test]
fn quoted_non_ascii_name_is_unquoted() {
    let diff = "diff --git \"a/\\303\\244.txt\" \"b/\\303\\244.txt\"\nindex 1..2 100644\n--- \"a/\\303\\244.txt\"\n+++ \"b/\\303\\244.txt\"\n@@ -1 +1 @@\n-a\n+b\n";
    let files = split_patch_by_file(diff);
    assert_eq!(files.first().map(|f| f.path.as_str()), Some("ä.txt"));
    assert!(files.first().is_some_and(|f| f.patch.ends_with("+b\n")));
}

#[test]
fn every_way_git_names_a_file_gives_its_new_path() {
    let cases = [
        (
            "content lines that look like headers are kept",
            "diff --git a/doc.md b/doc.md\n--- a/doc.md\n+++ b/doc.md\n@@ -0,0 +1 @@\n+++ b/other\n",
            "doc.md",
        ),
        (
            "unquoted non ascii name is kept",
            "diff --git a/ä.txt b/ä.txt\n--- a/ä.txt\n+++ b/ä.txt\n@@ -1 +1 @@\n-a\n+b\n",
            "ä.txt",
        ),
        (
            "quoted name without content lines uses header",
            "diff --git \"a/\\303\\244.png\" \"b/\\303\\244.png\"\nnew file mode 100644\nBinary files /dev/null and \"b/\\303\\244.png\" differ\n",
            "ä.png",
        ),
        (
            "quoted deleted file uses old name",
            "diff --git \"a/gone \\\"x\\\".txt\" \"b/gone \\\"x\\\".txt\"\ndeleted file mode 100644\n--- \"a/gone \\\"x\\\".txt\"\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n",
            "gone \"x\".txt",
        ),
        (
            "rename whose old name contains ` b/` uses rename to",
            "diff --git a/dir.txt b/new b/dir.txt\nsimilarity index 100%\nrename from dir.txt b/new\nrename to dir.txt\n",
            "dir.txt",
        ),
        (
            "rename with changes uses new line",
            "diff --git a/x b/y b/z\nsimilarity index 90%\nrename from x b/y\nrename to z\n--- a/x b/y\n+++ b/z\n@@ -1 +1 @@\n-a\n+b\n",
            "z",
        ),
        (
            "quoted rename to is unquoted",
            "diff --git a/old.txt \"b/\\303\\251t\\303\\251.txt\"\nsimilarity index 100%\nrename from old.txt\nrename to \"\\303\\251t\\303\\251.txt\"\n",
            "été.txt",
        ),
        (
            "unchanged name containing ` b/` is split in the middle",
            "diff --git a/a b/c b/a b/c\nnew file mode 100644\nBinary files /dev/null and b/a b/c differ\n",
            "a b/c",
        ),
        (
            "name with space drops the trailing tab",
            "diff --git a/my file.txt b/my file.txt\n--- a/my file.txt\t\n+++ b/my file.txt\t\n@@ -1 +1 @@\n-a\n+b\n",
            "my file.txt",
        ),
    ];
    for (case, diff, path) in cases {
        assert_eq!(paths(diff), [path], "{case}");
    }
}

#[test]
fn unquote_decodes_escapes() {
    assert_eq!(
        unquote("\"a\\tb\\\\c\\\"d\\n\" rest"),
        Some(("a\tb\\c\"d\n".to_owned(), " rest"))
    );
    assert_eq!(unquote("\"unterminated"), None);
    assert_eq!(unquote("\"bad \\q\""), None);
    assert_eq!(unquote("\"bad \\38x\""), None);
    assert_eq!(unquote("plain"), None);
}

/// Quotes `name` the way Git does (`quote_c_style`).
fn git_quote(name: &str) -> String {
    let mut out = String::from("\"");
    for &byte in name.as_bytes() {
        match byte {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            0x20..=0x7e => out.push(char::from(byte)),
            other => {
                let _ = write!(out, "\\{other:03o}");
            }
        }
    }
    out.push('"');
    out
}

proptest::proptest! {
    #[test]
    fn quoted_names_round_trip(name in "[^\\x00\\r]{1,20}") {
        let quoted_b = git_quote(&format!("b/{name}"));
        let diff = format!(
            "diff --git {} {quoted_b}\n--- {}\n+++ {quoted_b}\n@@ -1 +1 @@\n-a\n+b\n",
            git_quote(&format!("a/{name}")),
            git_quote(&format!("a/{name}")),
        );
        proptest::prop_assert_eq!(paths(&diff), [name]);
    }
}
