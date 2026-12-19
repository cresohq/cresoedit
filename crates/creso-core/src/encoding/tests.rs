//! Unit and property tests for [`super::TextEncoding`]: detection, decoding, encoding.

use std::error::Error;

use proptest::prelude::*;

use super::single_byte::SingleByte;
use super::{
    DecodeError, DecodedText, ENCODING_CHOICES, OpenEncoding, TextEncoding, UnrepresentableChar,
};

fn detect(bytes: &[u8]) -> Result<DecodedText, DecodeError> {
    TextEncoding::detect_and_decode(bytes.to_vec())
}

fn decoded(text: &str, encoding: TextEncoding) -> DecodedText {
    DecodedText {
        text: text.to_owned(),
        encoding,
    }
}

fn utf16(text: &str, little: bool) -> Vec<u8> {
    text.encode_utf16()
        .flat_map(|unit| {
            if little {
                unit.to_le_bytes()
            } else {
                unit.to_be_bytes()
            }
        })
        .collect()
}

#[test]
fn menu_lists_the_supported_encodings_once() {
    let labels: Vec<_> = ENCODING_CHOICES.iter().map(|e| e.label()).collect();
    assert_eq!(
        labels,
        [
            "UTF-8",
            "UTF-8 with BOM",
            "UTF-16 LE",
            "UTF-16 BE",
            "Windows-1252",
            "ISO-8859-1",
            "ISO-8859-15"
        ]
    );
    assert_eq!(TextEncoding::Utf16LeNoBom.choice(), TextEncoding::Utf16Le);
    assert_eq!(TextEncoding::Utf16BeNoBom.choice(), TextEncoding::Utf16Be);
    assert_eq!(TextEncoding::Iso8859_1.choice(), TextEncoding::Iso8859_1);
}

#[test]
fn valid_utf8_and_empty_files_are_utf8() {
    assert_eq!(
        detect("héllo €\n".as_bytes()),
        Ok(decoded("héllo €\n", TextEncoding::Utf8))
    );
    assert_eq!(detect(b""), Ok(decoded("", TextEncoding::Utf8)));
    // Text with an occasional null byte stays UTF-8 when it does not look like UTF-16.
    assert_eq!(
        detect(b"a\0bcdefgh"),
        Ok(decoded("a\0bcdefgh", TextEncoding::Utf8))
    );
}

#[test]
fn byte_order_marks_decide() {
    assert_eq!(
        detect(b"\xEF\xBB\xBFhi"),
        Ok(decoded("hi", TextEncoding::Utf8Bom))
    );
    let mut le = b"\xFF\xFE".to_vec();
    le.extend(utf16("Grüße", true));
    assert_eq!(detect(&le), Ok(decoded("Grüße", TextEncoding::Utf16Le)));
    let mut be = b"\xFE\xFF".to_vec();
    be.extend(utf16("Grüße 😀", false));
    assert_eq!(detect(&be), Ok(decoded("Grüße 😀", TextEncoding::Utf16Be)));
}

#[test]
fn a_byte_order_mark_with_invalid_text_falls_back_to_detection() {
    assert_eq!(
        detect(b"\xEF\xBB\xBF\xFF"),
        Ok(decoded("ï»¿ÿ", TextEncoding::Windows1252))
    );
}

#[test]
fn utf16_without_byte_order_mark_is_detected_when_obvious() {
    // ASCII in UTF-16 is valid UTF-8 as well, but full of null bytes.
    assert_eq!(
        detect(&utf16("hello\nworld\n", true)),
        Ok(decoded("hello\nworld\n", TextEncoding::Utf16LeNoBom))
    );
    assert_eq!(
        detect(&utf16("Grüße aus Köln\n", false)),
        Ok(decoded("Grüße aus Köln\n", TextEncoding::Utf16BeNoBom))
    );
    assert_eq!(
        detect(&utf16("Grüße aus Köln\n", true)),
        Ok(decoded("Grüße aus Köln\n", TextEncoding::Utf16LeNoBom))
    );
}

#[test]
fn mostly_null_utf8_is_binary_but_marked_or_sparse_nulls_stay_text() {
    // Zero-filled and sparse files are valid UTF-8, but never text.
    assert_eq!(detect(&[0; 4096]), Err(DecodeError::Binary));
    assert_eq!(detect(b"head\0\0\0\0\0\0"), Err(DecodeError::Binary));
    // A text header longer than the sample does not hide the zeros after it.
    let mut header = "ÿ".repeat(super::SAMPLE_BYTES).into_bytes();
    header.resize(header.len() * 4, 0);
    assert_eq!(detect(&header), Err(DecodeError::Binary));
    assert_eq!(
        TextEncoding::decode_preferring(vec![0; 64], TextEncoding::Utf8),
        Err(DecodeError::Binary)
    );
    // A byte order mark or an explicit encoding still decides.
    let mut marked = b"\xEF\xBB\xBF".to_vec();
    marked.extend([0; 8]);
    assert_eq!(
        detect(&marked),
        Ok(decoded("\0\0\0\0\0\0\0\0", TextEncoding::Utf8Bom))
    );
    assert_eq!(
        TextEncoding::decode_exact(vec![0; 4], TextEncoding::Utf8),
        Ok(decoded("\0\0\0\0", TextEncoding::Utf8))
    );
    // Isolated null bytes in text are no reason to refuse it.
    let mut text = "line\n".repeat(400).into_bytes();
    text.extend(b"\0end\0");
    assert!(detect(&text).is_ok_and(|text| text.encoding == TextEncoding::Utf8));
}

#[test]
fn binary_prefix_spots_zero_filled_samples_only() {
    let sample = |fill: u8| vec![fill; super::SAMPLE_BYTES];
    assert!(super::binary_prefix(&sample(0)));
    assert!(!super::binary_prefix(&sample(b'a')));
    assert!(!super::binary_prefix(&[0; 100]));
    let mut marked = b"\xEF\xBB\xBF".to_vec();
    marked.resize(super::SAMPLE_BYTES, 0);
    assert!(!super::binary_prefix(&marked));
    let utf16: Vec<u8> = utf16("abcd", true)
        .into_iter()
        .cycle()
        .take(super::SAMPLE_BYTES)
        .collect();
    assert!(!super::binary_prefix(&utf16));
}

#[test]
fn other_text_is_windows_1252() {
    assert_eq!(
        detect(b"caf\xE9 \x80 \x93x\x94"),
        Ok(decoded("café € “x”", TextEncoding::Windows1252))
    );
}

#[test]
fn binary_files_are_rejected() {
    assert_eq!(
        detect(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\xFF"),
        Err(DecodeError::Binary)
    );
    let controls: Vec<u8> = (0..64)
        .map(|i| if i % 4 == 0 { 0xFF } else { 0x01 })
        .collect();
    assert_eq!(detect(&controls), Err(DecodeError::Binary));
    assert_eq!(
        TextEncoding::decode_preferring(b"\xFF\0\x01".to_vec(), TextEncoding::Iso8859_1),
        Err(DecodeError::Binary)
    );
}

#[test]
fn a_reload_keeps_a_chosen_single_byte_encoding() {
    let prefer = |bytes: &[u8], encoding| TextEncoding::decode_preferring(bytes.to_vec(), encoding);
    assert_eq!(
        prefer(b"\xA4 5", TextEncoding::Iso8859_15),
        Ok(decoded("€ 5", TextEncoding::Iso8859_15))
    );
    assert_eq!(
        prefer(b"plain", TextEncoding::Iso8859_1),
        Ok(decoded("plain", TextEncoding::Iso8859_1))
    );
    // UTF-8 with non-ASCII text or a byte order mark wins over the old choice.
    assert_eq!(
        prefer("café".as_bytes(), TextEncoding::Iso8859_1),
        Ok(decoded("café", TextEncoding::Utf8))
    );
    assert_eq!(
        prefer(b"\xEF\xBB\xBFx", TextEncoding::Windows1252),
        Ok(decoded("x", TextEncoding::Utf8Bom))
    );
    // A Unicode preference detects again.
    assert_eq!(
        prefer(b"caf\xE9", TextEncoding::Utf8),
        Ok(decoded("café", TextEncoding::Windows1252))
    );
}

#[test]
fn reopening_with_an_encoding_decodes_exactly_that() {
    let exact = |bytes: &[u8], encoding| TextEncoding::decode_exact(bytes.to_vec(), encoding);
    assert_eq!(
        exact(b"\xA4", TextEncoding::Iso8859_15),
        Ok(decoded("€", TextEncoding::Iso8859_15))
    );
    assert_eq!(
        exact(b"\xA4", TextEncoding::Iso8859_1),
        Ok(decoded("¤", TextEncoding::Iso8859_1))
    );
    assert_eq!(
        exact(b"\xA4", TextEncoding::Utf8),
        Err(DecodeError::Invalid(TextEncoding::Utf8))
    );
    assert_eq!(
        exact(b"\xEF\xBB\xBFa", TextEncoding::Utf8),
        Ok(decoded("a", TextEncoding::Utf8Bom))
    );
    assert_eq!(
        exact(b"a", TextEncoding::Utf8Bom),
        Ok(decoded("a", TextEncoding::Utf8))
    );
    assert_eq!(
        exact(b"a\0", TextEncoding::Utf16Le),
        Ok(decoded("a", TextEncoding::Utf16LeNoBom))
    );
    assert_eq!(
        exact(b"\xFF\xFEa\0", TextEncoding::Utf16Le),
        Ok(decoded("a", TextEncoding::Utf16Le))
    );
    assert_eq!(
        exact(b"\0a\0", TextEncoding::Utf16Be),
        Err(DecodeError::Invalid(TextEncoding::Utf16Be))
    );
    // An unpaired surrogate is not valid UTF-16.
    assert_eq!(
        exact(b"\x00\xD8", TextEncoding::Utf16LeNoBom),
        Err(DecodeError::Invalid(TextEncoding::Utf16Le))
    );
    assert_eq!(
        OpenEncoding::Exact(TextEncoding::Windows1252).decode(b"\x80".to_vec()),
        Ok(decoded("€", TextEncoding::Windows1252))
    );
}

#[test]
fn saving_writes_the_byte_order_mark_and_code_units() -> Result<(), Box<dyn Error>> {
    assert_eq!(TextEncoding::Utf8Bom.encode_file("a")?, b"\xEF\xBB\xBFa");
    assert_eq!(
        TextEncoding::Utf16Le.encode_file("a😀")?,
        b"\xFF\xFEa\0\x3D\xD8\x00\xDE"
    );
    assert_eq!(TextEncoding::Utf16BeNoBom.encode_file("a")?, b"\0a");
    assert_eq!(
        TextEncoding::Windows1252.encode_file("€‘’")?,
        b"\x80\x91\x92"
    );
    assert_eq!(TextEncoding::Iso8859_15.encode_file("€Ÿ")?, b"\xA4\xBE");
    assert_eq!(TextEncoding::Utf8.encode_fragment("x")?.as_ref(), b"x");
    Ok(())
}

#[test]
fn unrepresentable_characters_are_named_with_their_line() {
    let err = TextEncoding::Iso8859_1.encode_file("price\nis 5 €");
    let expected = UnrepresentableChar {
        ch: '€',
        line: 2,
        encoding: TextEncoding::Iso8859_1,
    };
    assert_eq!(err, Err(expected));
    assert_eq!(
        expected.to_string(),
        "“€” (U+20AC) on line 2 cannot be saved in ISO-8859-1. Remove it or choose another encoding in the status bar"
    );
    let hidden = UnrepresentableChar {
        ch: '\u{2028}',
        line: 1,
        encoding: TextEncoding::Windows1252,
    };
    assert!(hidden.to_string().starts_with("U+2028 on line 1"));
    assert!(TextEncoding::Iso8859_15.encode_file("¤").is_err());
    assert!(TextEncoding::Windows1252.encode_file("\u{0080}").is_err());
    let io = std::io::Error::new(std::io::ErrorKind::InvalidData, expected);
    assert_eq!(UnrepresentableChar::from_io(&io), Some(expected));
    assert_eq!(
        UnrepresentableChar::from_io(&std::io::Error::other("x")),
        None
    );
}

#[test]
fn lossy_decoding_drops_the_mark_and_replaces_invalid_bytes() {
    assert_eq!(TextEncoding::Utf8Bom.decode_lossy(b"\xEF\xBB\xBFa"), "a");
    assert_eq!(TextEncoding::Utf8.decode_lossy(b"a\xFF"), "a\u{FFFD}");
    assert_eq!(
        TextEncoding::Utf16Le.decode_lossy(b"\xFF\xFEa\0b"),
        "a\u{FFFD}"
    );
    assert_eq!(
        TextEncoding::Utf16BeNoBom.decode_lossy(b"\xD8\x00"),
        "\u{FFFD}"
    );
    assert_eq!(TextEncoding::Windows1252.decode_lossy(b"\x80"), "€");
}

#[test]
fn display_decoding_uses_the_known_encoding_or_detects_one() {
    let shown = TextEncoding::decode_for_display(b"+caf\xE9", Some(TextEncoding::Iso8859_15));
    assert_eq!(
        shown,
        DecodedText {
            text: "+café".into(),
            encoding: TextEncoding::Iso8859_15
        }
    );
    let shown = TextEncoding::decode_for_display(b"-\x80", None);
    assert_eq!(
        shown,
        DecodedText {
            text: "-€".into(),
            encoding: TextEncoding::Windows1252
        }
    );
    let shown = TextEncoding::decode_for_display(b"\xFF\0\x01", None);
    assert_eq!(
        shown,
        DecodedText {
            text: "\u{FFFD}\0\u{1}".into(),
            encoding: TextEncoding::Utf8
        }
    );
}

#[test]
fn single_byte_code_pages_are_bijective() {
    for code_page in [
        SingleByte::Windows1252,
        SingleByte::Latin1,
        SingleByte::Latin9,
    ] {
        let mut seen = std::collections::HashSet::new();
        for byte in 0..=u8::MAX {
            let ch = code_page.decode_byte(byte);
            assert!(seen.insert(ch), "{code_page:?} decodes two bytes to {ch:?}");
            assert_eq!(
                code_page.encode_char(ch),
                Some(byte),
                "{code_page:?} {byte:#x}"
            );
        }
    }
}

proptest! {
    #[test]
    fn single_byte_files_round_trip_byte_for_byte(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
        for encoding in [TextEncoding::Windows1252, TextEncoding::Iso8859_1, TextEncoding::Iso8859_15] {
            let decoded = TextEncoding::decode_exact(bytes.clone(), encoding)
                .map_err(|err| TestCaseError::fail(err.to_string()))?;
            prop_assert_eq!(decoded.encoding, encoding);
            let encoded = encoding.encode_file(&decoded.text)
                .map_err(|err| TestCaseError::fail(err.to_string()))?;
            prop_assert_eq!(&encoded, &bytes);
        }
    }

    #[test]
    fn single_byte_encoding_inverts_decoding(ch in any::<char>()) {
        for code_page in [SingleByte::Windows1252, SingleByte::Latin1, SingleByte::Latin9] {
            if let Some(byte) = code_page.encode_char(ch) {
                prop_assert_eq!(code_page.decode_byte(byte), ch);
            }
        }
    }

    #[test]
    fn unicode_files_round_trip_through_detection(text in "[^\u{0}\u{FEFF}]{0,256}") {
        for encoding in [
            TextEncoding::Utf8Bom,
            TextEncoding::Utf16Le,
            TextEncoding::Utf16Be,
        ] {
            let bytes = encoding.encode_file(&text)
                .map_err(|err| TestCaseError::fail(err.to_string()))?;
            let decoded = TextEncoding::detect_and_decode(bytes.clone())
                .map_err(|err| TestCaseError::fail(err.to_string()))?;
            prop_assert_eq!(&decoded.text, &text);
            prop_assert_eq!(decoded.encoding, encoding);
            prop_assert_eq!(decoded.encoding.encode_file(&decoded.text).ok(), Some(bytes));
        }
        let decoded = TextEncoding::detect_and_decode(text.clone().into_bytes())
            .map_err(|err| TestCaseError::fail(err.to_string()))?;
        prop_assert_eq!(decoded, DecodedText { text, encoding: TextEncoding::Utf8 });
    }

    #[test]
    fn a_binary_prefix_stays_binary_whatever_follows(
        fill in prop::sample::select(vec![0_u8, b'a', 0x01, 0xC3, 0xFF]),
        pokes in proptest::collection::vec((0..super::SAMPLE_BYTES, any::<u8>()), 0..64),
        rest in proptest::collection::vec(any::<u8>(), 0..64),
    ) {
        let mut bytes = vec![fill; super::SAMPLE_BYTES];
        for (index, byte) in pokes {
            if let Some(slot) = bytes.get_mut(index) {
                *slot = byte;
            }
        }
        prop_assume!(super::binary_prefix(&bytes));
        bytes.extend(rest);
        prop_assert_eq!(detect(&bytes), Err(DecodeError::Binary));
        for preferred in [TextEncoding::Utf8, TextEncoding::Utf16Le, TextEncoding::Windows1252] {
            prop_assert_eq!(
                TextEncoding::decode_preferring(bytes.clone(), preferred),
                Err(DecodeError::Binary)
            );
        }
    }

    #[test]
    fn utf16_without_mark_round_trips_exactly(text in "\\PC{0,128}") {
        for encoding in [TextEncoding::Utf16LeNoBom, TextEncoding::Utf16BeNoBom] {
            let bytes = encoding.encode_file(&text)
                .map_err(|err| TestCaseError::fail(err.to_string()))?;
            let decoded = TextEncoding::decode_exact(bytes, encoding)
                .map_err(|err| TestCaseError::fail(err.to_string()))?;
            prop_assert_eq!(decoded, DecodedText { text: text.clone(), encoding });
        }
    }
}
