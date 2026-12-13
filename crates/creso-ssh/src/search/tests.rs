use super::*;
use crate::runner::LocalShell;
use std::error::Error;

fn query(pattern: &str) -> SearchQuery {
    SearchQuery {
        pattern: pattern.to_owned(),
        regex: false,
        case_sensitive: false,
        whole_word: false,
        respect_gitignore: true,
        max_lines: 100,
    }
}

#[test]
fn parses_matches() {
    let hits = parse_hits(b"./src/a.rs\x0012:fn main() {}\r\nb:c.txt\x003:x: y\nbroken\n");
    assert_eq!(
        hits,
        [
            RemoteHit {
                path: "src/a.rs".into(),
                line: 12,
                text: "fn main() {}".into()
            },
            RemoteHit {
                path: "b:c.txt".into(),
                line: 3,
                text: "x: y".into()
            },
        ]
    );
}

#[test]
fn searches_a_folder() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    std::fs::create_dir_all(dir.path().join("src"))?;
    std::fs::create_dir_all(dir.path().join("node_modules"))?;
    std::fs::write(dir.path().join("src/lib.rs"), "let Needle = 1;\nnothing\n")?;
    std::fs::write(dir.path().join("node_modules/x.js"), "needle\n")?;
    let root = dir.path().to_str().ok_or("utf-8")?;
    let hits = search(&LocalShell, root, &query("needle"))?;
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(
        hits.first().map(|h| (h.path.as_str(), h.line)),
        Some(("src/lib.rs", 1))
    );
    let mut exact = query("needle");
    exact.case_sensitive = true;
    exact.respect_gitignore = false;
    let none = search(&LocalShell, root, &exact)?;
    assert!(none.iter().all(|hit| hit.text.contains("needle")));
    assert_eq!(search(&LocalShell, root, &query(""))?.len(), 0);
    Ok(())
}

#[test]
fn limits_and_flags_are_in_the_script() {
    let mut q = query("a'b");
    q.regex = true;
    q.whole_word = true;
    q.max_lines = 7;
    let script = search_script("/srv/app", &q);
    assert!(script.contains("-e 'a'\\''b'"));
    assert!(script.contains("head -n 7"));
    assert!(
        !script.contains("grep -r"),
        "regex never falls back to grep -E"
    );
    assert!(!script.contains(" -F"));
    assert!(script.contains("rg --null --line-number --no-heading --color never -i -w"));
    let literal = search_script("/srv/app", &query("x"));
    assert!(literal.contains("grep -r -n -I --null -F -i"));
}

#[test]
fn reports_failures_hidden_by_the_pipe() -> Result<(), Box<dyn Error>> {
    assert_eq!(
        split_status("rg: bad\ncreso-search-exit:2\n"),
        (Some(2), "rg: bad".to_owned())
    );
    let dir = tempfile::tempdir()?;
    let missing = dir.path().join("gone");
    let err = search(&LocalShell, missing.to_str().ok_or("utf-8")?, &query("x"));
    assert!(matches!(err, Err(SshError::Remote(_))), "{err:?}");
    // An unbalanced regex is refused by rg, or by the missing-rg message.
    let mut bad = query("(");
    bad.regex = true;
    let err = search(&LocalShell, dir.path().to_str().ok_or("utf-8")?, &bad);
    assert!(matches!(err, Err(SshError::Remote(_))), "{err:?}");
    Ok(())
}

/// A local shell where `command -v` finds nothing, like a host without ripgrep.
struct NoRipgrep;

impl Runner for NoRipgrep {
    fn host(&self) -> &'static str {
        "local"
    }

    fn command(&self, script: &str) -> Result<std::process::Command, SshError> {
        LocalShell.command(&format!("command() {{ return 1; }}\n{script}"))
    }
}

#[test]
fn regex_without_ripgrep_reports_it() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("a.txt"), "needle\n")?;
    let root = dir.path().to_str().ok_or("utf-8")?;
    let mut regex = query("needle");
    regex.regex = true;
    let err = search(&NoRipgrep, root, &regex);
    assert!(
        matches!(&err, Err(SshError::Remote(message)) if message == NEEDS_RG),
        "{err:?}"
    );
    // Literal text still works through `grep`.
    let hits = search(&NoRipgrep, root, &query("needle"))?;
    assert_eq!(hits.len(), 1, "{hits:?}");
    Ok(())
}
