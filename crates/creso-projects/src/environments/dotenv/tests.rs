use proptest::prelude::*;

use super::*;

fn values(import: &DotEnvImport) -> Vec<(&str, &str)> {
    import
        .vars
        .iter()
        .map(|var| (var.key.as_str(), var.value.as_str()))
        .collect()
}

#[test]
fn reads_plain_quoted_exported_and_commented_lines() {
    let text = "# comment\n\nexport API_URL=https://x.test/path?a=1 # note\nNAME='single # kept'\nMSG=\"line\\nnext \\\"q\\\"\"\nEMPTY=\nHASH=a#b\n";
    let import = parse_dotenv(text);
    assert!(import.issues.is_empty(), "{:?}", import.issues);
    assert_eq!(
        values(&import),
        vec![
            ("API_URL", "https://x.test/path?a=1"),
            ("NAME", "single # kept"),
            ("MSG", "line\nnext \"q\""),
            ("EMPTY", ""),
            ("HASH", "a#b"),
        ]
    );
}

#[test]
fn never_expands_shell_expressions() {
    let text = "A=$HOME\nB=${USER}\nC=$(rm -rf /)\nD=`id`\nE=\"$(whoami) ${X}\"\n";
    let import = parse_dotenv(text);
    assert_eq!(
        values(&import),
        vec![
            ("A", "$HOME"),
            ("B", "${USER}"),
            ("C", "$(rm -rf /)"),
            ("D", "`id`"),
            ("E", "$(whoami) ${X}"),
        ]
    );
}

#[test]
fn multiline_quotes_and_last_definition_wins() {
    let text = "KEY=\"-----BEGIN\nabc\n-----END\"\nA=1\nA=2\n";
    let import = parse_dotenv(text);
    assert_eq!(
        values(&import),
        vec![("KEY", "-----BEGIN\nabc\n-----END"), ("A", "2")]
    );
}

#[test]
fn reports_invalid_lines_and_keeps_going() {
    let text = "just text\n1A=x\nOK=yes\nBAD=\"open\nNEXT=1\nX='a' trailing\n";
    let import = parse_dotenv(text);
    assert_eq!(values(&import), vec![("OK", "yes"), ("NEXT", "1")]);
    let lines: Vec<usize> = import.issues.iter().map(|issue| issue.line).collect();
    assert_eq!(lines, vec![1, 2, 4, 6]);
}

#[test]
fn marks_credentials_as_secret() {
    let import = parse_dotenv("API_URL=x\nGITHUB_TOKEN=y\nDB_PASSWORD=z\n");
    let secret: Vec<bool> = import.vars.iter().map(|var| var.secret).collect();
    assert_eq!(secret, vec![false, true, true]);
}

#[test]
fn names_imports_after_the_file() {
    assert_eq!(import_name_for(".env.staging"), "Staging");
    assert_eq!(import_name_for("production.env"), "Production");
    assert_eq!(import_name_for(".env"), "Imported");
    assert_eq!(import_name_for("vars"), "Vars");
}

proptest! {
    #[test]
    fn double_quoted_values_round_trip(
        key in "[A-Z_][A-Z0-9_]{0,12}",
        value in "[ -~\\n\\t]{0,40}",
    ) {
        let escaped = value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\t', "\\t");
        let import = parse_dotenv(&format!("{key}=\"{escaped}\"\n"));
        prop_assert!(import.issues.is_empty());
        prop_assert_eq!(values(&import), vec![(key.as_str(), value.as_str())]);
    }
}
