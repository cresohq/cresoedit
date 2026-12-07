use super::*;
use proptest::prelude::*;

const CSI_8BIT: char = '\u{9b}';

fn bracketed(inner: &[u8]) -> Vec<u8> {
    [BRACKETED_PASTE_START, inner, BRACKETED_PASTE_END].concat()
}

#[test]
fn empty_text_sends_nothing() {
    assert_eq!(encode_paste("", false), Vec::<u8>::new());
    assert_eq!(encode_paste("", true), Vec::<u8>::new());
}

#[test]
fn plain_text_passes_through_without_brackets() {
    assert_eq!(encode_paste("ls -la", false), b"ls -la");
}

#[test]
fn bracketed_mode_wraps_text() {
    assert_eq!(encode_paste("ls -la", true), bracketed(b"ls -la"));
}

#[test]
fn trailing_newline_stays_inside_the_bracket() {
    assert_eq!(encode_paste("echo hi\n", true), bracketed(b"echo hi\r"));
}

#[test]
fn trailing_newline_becomes_carriage_return_without_brackets() {
    assert_eq!(encode_paste("echo hi\n", false), b"echo hi\r");
}

#[test]
fn crlf_and_lf_become_single_carriage_returns() {
    let text = "one\r\ntwo\nthree\rfour";
    assert_eq!(encode_paste(text, false), b"one\rtwo\rthree\rfour");
    assert_eq!(
        encode_paste(text, true),
        bracketed(b"one\rtwo\rthree\rfour")
    );
}

#[test]
fn blank_lines_are_kept() {
    assert_eq!(encode_paste("a\r\n\r\nb\n\n", false), b"a\r\rb\r\r");
}

#[test]
fn embedded_bracket_end_cannot_close_the_paste_early() {
    let text = "safe\u{1b}[201~rm -rf ~\n";
    assert_eq!(encode_paste(text, true), bracketed(b"safe[201~rm -rf ~\r"));
}

#[test]
fn eight_bit_csi_is_removed_in_bracketed_mode() {
    let text = "a\u{9b}201~b";
    assert_eq!(encode_paste(text, true), bracketed(b"a201~b"));
}

#[test]
fn escape_bytes_pass_through_without_brackets() {
    assert_eq!(encode_paste("\u{1b}[1m", false), b"\x1b[1m");
}

#[test]
fn multibyte_text_is_kept_intact() {
    let text = "grüße 🚀\n";
    let expected = "grüße 🚀\r";
    assert_eq!(encode_paste(text, true), bracketed(expected.as_bytes()));
}

proptest! {
    #[test]
    fn bracketed_paste_has_exactly_one_end_marker_and_no_line_feeds(text in "\\PC*|[\\x1b\\x9b\\r\\n\\[201~a]*") {
        let encoded = encode_paste(&text, true);
        if text.is_empty() {
            prop_assert!(encoded.is_empty());
        } else {
            prop_assert!(encoded.starts_with(BRACKETED_PASTE_START));
            prop_assert!(encoded.ends_with(BRACKETED_PASTE_END));
            let inner = encoded
                .get(BRACKETED_PASTE_START.len()..encoded.len() - BRACKETED_PASTE_END.len())
                .unwrap_or_default();
            prop_assert!(!inner.contains(&0x1b));
            prop_assert!(!inner.contains(&b'\n'));
            let inner = std::str::from_utf8(inner);
            prop_assert!(inner.is_ok());
            prop_assert!(!inner.unwrap_or_default().contains(CSI_8BIT));
        }
    }

    #[test]
    fn unbracketed_paste_never_sends_line_feeds(text in "\\PC*|[\\r\\na]*") {
        let encoded = encode_paste(&text, false);
        prop_assert!(!encoded.contains(&b'\n'));
    }
}
