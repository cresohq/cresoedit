use super::*;
use proptest::prelude::*;

const CSI_8BIT: char = '\u{9b}';

fn bracketed(inner: &[u8]) -> Vec<u8> {
    [BRACKETED_PASTE_START, inner, BRACKETED_PASTE_END].concat()
}

#[test]
fn pasted_text_is_encoded_for_the_program() {
    let crlf_mix = "one\r\ntwo\nthree\rfour";
    // (case, pasted text, bracketed paste is on, sent bytes)
    let cases: &[(&str, &str, bool, Vec<u8>)] = &[
        ("empty text sends nothing", "", false, Vec::new()),
        ("empty text sends no brackets", "", true, Vec::new()),
        (
            "plain text passes through",
            "ls -la",
            false,
            b"ls -la".to_vec(),
        ),
        (
            "bracketed mode wraps text",
            "ls -la",
            true,
            bracketed(b"ls -la"),
        ),
        (
            "a trailing newline stays inside the bracket",
            "echo hi\n",
            true,
            bracketed(b"echo hi\r"),
        ),
        (
            "a trailing newline becomes a carriage return",
            "echo hi\n",
            false,
            b"echo hi\r".to_vec(),
        ),
        (
            "CRLF and LF become single carriage returns",
            crlf_mix,
            false,
            b"one\rtwo\rthree\rfour".to_vec(),
        ),
        (
            "CRLF and LF become single carriage returns in brackets",
            crlf_mix,
            true,
            bracketed(b"one\rtwo\rthree\rfour"),
        ),
        (
            "blank lines are kept",
            "a\r\n\r\nb\n\n",
            false,
            b"a\r\rb\r\r".to_vec(),
        ),
        (
            "an embedded bracket end cannot close the paste early",
            "safe\u{1b}[201~rm -rf ~\n",
            true,
            bracketed(b"safe[201~rm -rf ~\r"),
        ),
        (
            "an 8-bit CSI is removed in bracketed mode",
            "a\u{9b}201~b",
            true,
            bracketed(b"a201~b"),
        ),
        (
            "escape bytes pass through without brackets",
            "\u{1b}[1m",
            false,
            b"\x1b[1m".to_vec(),
        ),
        (
            "multibyte text is kept intact",
            "grüße 🚀\n",
            true,
            bracketed("grüße 🚀\r".as_bytes()),
        ),
    ];
    for (case, text, brackets, sent) in cases {
        assert_eq!(&encode_paste(text, *brackets), sent, "{case}");
    }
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
