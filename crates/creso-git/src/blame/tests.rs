
use super::{LineBlame, parse_blame_porcelain};

const SAMPLE_PORCELAIN: &str = "\
e78252f0b0951f4a737a0b59b0f8d04787449e2c 1 1 2
author Ada Lovelace
author-mail <ada@example.com>
author-time 1700000000
author-tz +0000
committer Ada Lovelace
committer-mail <ada@example.com>
committer-time 1700000000
committer-tz +0000
summary Initial engine setup
boundary
filename src/main.rs
\tfn main() {
e78252f0b0951f4a737a0b59b0f8d04787449e2c 2 2
\t    // author fake header in code
1111111111111111111111111111111111111111 3 3 1
author Grace Hopper
author-mail <grace@example.com>
author-time 1700086400
author-tz +0100
committer Grace Hopper
committer-mail <grace@example.com>
committer-time 1700086400
committer-tz +0100
summary Add greeting line
previous e78252f0b0951f4a737a0b59b0f8d04787449e2c src/main.rs
filename src/main.rs
\t    println!(\"hi\");
0000000000000000000000000000000000000000 4 4 1
author Not Committed Yet
author-mail <not.committed.yet>
author-time 1700090000
author-tz +0000
committer Not Committed Yet
committer-mail <not.committed.yet>
committer-time 1700090000
committer-tz +0000
summary Version of src/main.rs from working tree
filename src/main.rs
\t}
";

#[test]
fn parses_repeated_commits_and_uncommitted_entries() -> Result<(), Box<dyn std::error::Error>> {
    let blame = parse_blame_porcelain(SAMPLE_PORCELAIN.as_bytes());
    assert_eq!(blame.len(), 4);

    let Some(LineBlame::Committed(first)) = blame.line(0) else {
        return Err("expected committed blame on line 0".into());
    };
    assert_eq!(first.short_hash, "e78252f");
    assert_eq!(first.author, "Ada Lovelace");
    assert_eq!(first.timestamp, 1_700_000_000);
    assert_eq!(first.summary, "Initial engine setup");

    // Second line omits headers in porcelain output and reuses the cached commit.
    assert_eq!(blame.line(1), Some(LineBlame::Committed(first)));

    let Some(LineBlame::Committed(third)) = blame.line(2) else {
        return Err("expected committed blame on line 2".into());
    };
    assert_eq!(third.author, "Grace Hopper");
    assert_eq!(third.summary, "Add greeting line");

    assert_eq!(blame.line(3), Some(LineBlame::Uncommitted));
    assert_eq!(blame.line(4), None);
    Ok(())
}

#[test]
fn handles_empty_and_non_utf8_source_lines() -> Result<(), Box<dyn std::error::Error>> {
    assert!(parse_blame_porcelain(b"").is_empty());

    let mut bytes = Vec::new();
    bytes.extend_from_slice(
        b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa 1 1 1\n\
author Dev\n\
author-time 42\n\
summary Binary-ish line\n\
filename data.txt\n\t",
    );
    bytes.extend_from_slice(&[0xff, 0xfe, b'\n']);

    let blame = parse_blame_porcelain(&bytes);
    assert_eq!(blame.len(), 1);
    let Some(LineBlame::Committed(commit)) = blame.line(0) else {
        return Err("expected committed blame".into());
    };
    assert_eq!(commit.author, "Dev");
    assert_eq!(commit.summary, "Binary-ish line");
    Ok(())
}

#[test]
fn remap_preserves_unchanged_commits_and_marks_edits_uncommitted() {
    let blame = parse_blame_porcelain(
        "\
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa 1 1 1
author Alice
author-time 100
summary First line
filename a.txt
\talpha
bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb 2 2 1
author Bob
author-time 200
summary Second line
filename a.txt
\tbeta
cccccccccccccccccccccccccccccccccccccccc 3 3 1
author Carol
author-time 300
summary Third line
filename a.txt
\tgamma
"
        .as_bytes(),
    );

    let head = "alpha\nbeta\ngamma\n";
    let current = "inserted\nalpha\nbeta edited\ngamma\n";
    let mapped = blame.remap_to_text(head, current);

    assert_eq!(mapped.len(), 4);
    assert_eq!(mapped.line(0), Some(LineBlame::Uncommitted));
    assert_eq!(
        mapped.line(1).map(|entry| match entry {
            LineBlame::Committed(c) => c.author.as_str(),
            LineBlame::Uncommitted => "",
        }),
        Some("Alice")
    );
    assert_eq!(mapped.line(2), Some(LineBlame::Uncommitted));
    assert_eq!(
        mapped.line(3).map(|entry| match entry {
            LineBlame::Committed(c) => c.author.as_str(),
            LineBlame::Uncommitted => "",
        }),
        Some("Carol")
    );
    // Trailing phantom line past EOF stays unannotated.
    assert_eq!(mapped.line(4), None);
}

#[test]
fn remap_returns_identical_blame_when_text_is_unchanged() {
    let blame = parse_blame_porcelain(SAMPLE_PORCELAIN.as_bytes());
    let text = "fn main() {\n    // author fake header in code\n    println!(\"hi\");\n}\n";
    assert_eq!(blame.remap_to_text(text, text), blame);
}
