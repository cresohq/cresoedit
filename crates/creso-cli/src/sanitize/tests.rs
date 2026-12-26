use super::{sanitize_line, sanitize_multiline};

#[test]
fn strips_csi_osc_and_two_byte_escape_sequences() {
    let raw = "\x1b[31mrm -rf /\x1b[0m \x1b]0;spoofed title\x07\x1b]8;;https://evil\x1b\\ok\x1b=";
    assert_eq!(sanitize_line(raw), "rm -rf / ok");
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
