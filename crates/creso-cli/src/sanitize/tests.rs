use super::{escape_multiline, sanitize_line, sanitize_multiline};

#[test]
fn prose_strips_csi_osc_and_two_byte_escape_sequences() {
    let raw = "\x1b[31mrm -rf /\x1b[0m \x1b]0;spoofed title\x07\x1b]8;;https://evil\x1b\\ok\x1b=";
    assert_eq!(sanitize_multiline(raw), "rm -rf / ok");
}

#[test]
fn single_line_escapes_newlines_tabs_and_control_chars() {
    let raw = "echo hi\n[permission required] fake\r\t\x00\x07\u{202e}txt";
    assert_eq!(
        sanitize_line(raw),
        "echo hi\\n[permission required] fake\\r\\t\\x00\\x07\\u{202e}txt"
    );
}

#[test]
fn multiline_preserves_newlines_and_tabs_and_drops_cr() {
    let raw = "line 1\r\n\tline 2\x1b[2J\x08!";
    assert_eq!(sanitize_multiline(raw), "line 1\n\tline 2\\x08!");
}

#[test]
fn approval_text_never_hides_what_follows_an_escape() {
    for (raw, visible) in [
        ("ls \x1b]; rm -rf important", r"ls \x1b]; rm -rf important"),
        ("ls \x1b[ && rm -rf x", r"ls \x1b[ && rm -rf x"),
        ("ls \x1bP; rm -rf x\x07", r"ls \x1bP; rm -rf x\x07"),
        ("ls \u{9b}2K; rm", r"ls \x9b2K; rm"),
        (
            "r\u{200b}m \u{e0041}\u{feff}",
            r"r\u{200b}m \u{e0041}\u{feff}",
        ),
    ] {
        assert_eq!(sanitize_line(raw), visible);
        assert_eq!(escape_multiline(raw), visible);
    }
}

#[test]
fn escape_multiline_keeps_line_breaks_and_shows_lone_carriage_returns() {
    assert_eq!(
        escape_multiline("rm -rf x\rls\r\n\tnext"),
        "rm -rf x\\rls\n\tnext"
    );
}
