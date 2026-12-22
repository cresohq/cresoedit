//! Text encodings of files on disk: detection when a file opens, decoding, and streaming encoding
//! when it is saved.
//!
//! UTF-8 files take the fast path: the bytes are validated once and become the text without a
//! copy. Other encodings are decoded into a UTF-8 `String`, and every decoder here is lossless for
//! the files it accepts, so saving unchanged text writes the original bytes again.

mod single_byte;

use std::borrow::Cow;
use std::fmt;
use std::io::{self, Write};

use single_byte::SingleByte;

/// UTF-8 byte order mark.
const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";
/// UTF-16 little-endian byte order mark.
const UTF16_LE_BOM: &[u8] = b"\xFF\xFE";
/// UTF-16 big-endian byte order mark.
const UTF16_BE_BOM: &[u8] = b"\xFE\xFF";
/// How many leading bytes the UTF-16 and binary heuristics look at.
pub(crate) const SAMPLE_BYTES: usize = 8 * 1024;

/// True only if no suffix can turn this sample into text under automatic detection.
/// A split UTF-8 sequence or UTF-16 surrogate pair needs the rest of the file.
/// Holds for [`OpenEncoding::Detect`] and [`OpenEncoding::Prefer`] alike.
pub(crate) fn binary_prefix(bytes: &[u8]) -> bool {
    if bytes.len() != SAMPLE_BYTES
        || bytes.starts_with(UTF16_LE_BOM)
        || bytes.starts_with(UTF16_BE_BOM)
        || guess_utf16(bytes).is_some()
    {
        return false;
    }
    match std::str::from_utf8(bytes) {
        Err(error) if error.error_len().is_some() => looks_binary(bytes),
        // Valid so far: any rest keeps it binary, as UTF-8 or (null bytes) as Windows-1252.
        _ => !bytes.starts_with(UTF8_BOM) && mostly_nul(bytes),
    }
}

/// The encoding a text file is read and written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextEncoding {
    /// UTF-8 without a byte order mark.
    #[default]
    Utf8,
    /// UTF-8 with a byte order mark.
    Utf8Bom,
    /// UTF-16 little-endian with a byte order mark.
    Utf16Le,
    /// UTF-16 big-endian with a byte order mark.
    Utf16Be,
    /// UTF-16 little-endian without a byte order mark (detected from the bytes).
    Utf16LeNoBom,
    /// UTF-16 big-endian without a byte order mark (detected from the bytes).
    Utf16BeNoBom,
    /// Windows-1252 (Western European, the fallback for text that is not UTF).
    Windows1252,
    /// ISO-8859-1 (Latin-1).
    Iso8859_1,
    /// ISO-8859-15 (Latin-9, Latin-1 with the euro sign).
    Iso8859_15,
}

/// The encodings offered in the status bar, in menu order.
pub const ENCODING_CHOICES: [TextEncoding; 7] = [
    TextEncoding::Utf8,
    TextEncoding::Utf8Bom,
    TextEncoding::Utf16Le,
    TextEncoding::Utf16Be,
    TextEncoding::Windows1252,
    TextEncoding::Iso8859_1,
    TextEncoding::Iso8859_15,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Endian {
    Little,
    Big,
}

impl TextEncoding {
    /// Short name for the status bar and menus.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 with BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Utf16LeNoBom => "UTF-16 LE without BOM",
            Self::Utf16BeNoBom => "UTF-16 BE without BOM",
            Self::Windows1252 => "Windows-1252",
            Self::Iso8859_1 => "ISO-8859-1",
            Self::Iso8859_15 => "ISO-8859-15",
        }
    }

    /// The encoding with this [`Self::label`].
    #[must_use]
    pub fn from_label(label: &str) -> Option<Self> {
        ENCODING_CHOICES
            .into_iter()
            .chain([Self::Utf16LeNoBom, Self::Utf16BeNoBom])
            .find(|encoding| encoding.label() == label)
    }

    /// The byte order mark written at the start of the file (empty when there is none).
    #[must_use]
    pub const fn bom(self) -> &'static [u8] {
        match self {
            Self::Utf8Bom => UTF8_BOM,
            Self::Utf16Le => UTF16_LE_BOM,
            Self::Utf16Be => UTF16_BE_BOM,
            _ => &[],
        }
    }

    /// Whether the file is UTF-8 (with or without byte order mark).
    #[must_use]
    pub const fn is_utf8(self) -> bool {
        matches!(self, Self::Utf8 | Self::Utf8Bom)
    }

    /// Whether the file is UTF-16 (either byte order, with or without byte order mark).
    #[must_use]
    pub const fn is_utf16(self) -> bool {
        self.utf16().is_some()
    }

    /// Whether every character takes one byte (Windows-1252, ISO-8859-1, ISO-8859-15).
    #[must_use]
    pub const fn is_single_byte(self) -> bool {
        self.single_byte().is_some()
    }

    /// The entry of [`ENCODING_CHOICES`] this encoding is shown as checked under (UTF-16 without
    /// byte order mark belongs to its UTF-16 entry).
    #[must_use]
    pub const fn choice(self) -> Self {
        match self {
            Self::Utf16LeNoBom => Self::Utf16Le,
            Self::Utf16BeNoBom => Self::Utf16Be,
            other => other,
        }
    }

    const fn single_byte(self) -> Option<SingleByte> {
        match self {
            Self::Windows1252 => Some(SingleByte::Windows1252),
            Self::Iso8859_1 => Some(SingleByte::Latin1),
            Self::Iso8859_15 => Some(SingleByte::Latin9),
            _ => None,
        }
    }

    const fn utf16(self) -> Option<Endian> {
        match self {
            Self::Utf16Le | Self::Utf16LeNoBom => Some(Endian::Little),
            Self::Utf16Be | Self::Utf16BeNoBom => Some(Endian::Big),
            _ => None,
        }
    }

    /// Detects the encoding of a file's bytes and decodes them.
    ///
    /// A byte order mark decides; otherwise valid UTF-8 is UTF-8 (unless it is clearly UTF-16
    /// with ASCII text, which is valid UTF-8 too, or mostly null bytes like a zero-filled or
    /// sparse binary); otherwise UTF-16 when the bytes clearly look like it; otherwise the file
    /// is Windows-1252 unless it looks binary.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError::Binary`] when the bytes look like a binary file.
    pub fn detect_and_decode(bytes: Vec<u8>) -> Result<DecodedText, DecodeError> {
        let bytes = match decode_with_bom(bytes) {
            Ok(decoded) => return Ok(decoded),
            Err(bytes) => bytes,
        };
        match String::from_utf8(bytes) {
            Ok(text) => {
                let sample = text
                    .as_bytes()
                    .get(..SAMPLE_BYTES)
                    .unwrap_or(text.as_bytes());
                if sample.contains(&0)
                    && let Some(decoded) = decode_guessed_utf16(text.as_bytes())
                {
                    return Ok(decoded);
                }
                // The sample alone decides for a large file's prefix ([`binary_prefix`]); the
                // whole file catches a text header followed by zeros.
                if mostly_nul(sample) || mostly_nul(text.as_bytes()) {
                    return Err(DecodeError::Binary);
                }
                Ok(DecodedText::new(text, Self::Utf8))
            }
            Err(err) => {
                let bytes = err.into_bytes();
                if let Some(decoded) = decode_guessed_utf16(&bytes) {
                    return Ok(decoded);
                }
                decode_single_byte(&bytes, SingleByte::Windows1252, Self::Windows1252)
            }
        }
    }

    /// Decodes a file that was open in `preferred` before (a reload after it changed on disk).
    ///
    /// Keeps a single-byte encoding the user chose as long as the bytes do not clearly say
    /// otherwise (a byte order mark, or UTF-8 with non-ASCII text); everything else is detected
    /// again like [`Self::detect_and_decode`].
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError::Binary`] when the bytes look like a binary file.
    pub fn decode_preferring(bytes: Vec<u8>, preferred: Self) -> Result<DecodedText, DecodeError> {
        let Some(code_page) = preferred.single_byte() else {
            return Self::detect_and_decode(bytes);
        };
        let bytes = match decode_with_bom(bytes) {
            Ok(decoded) => return Ok(decoded),
            Err(bytes) => bytes,
        };
        if !bytes.is_ascii() && std::str::from_utf8(&bytes).is_ok() {
            return Self::detect_and_decode(bytes);
        }
        decode_single_byte(&bytes, code_page, preferred)
    }

    /// Decodes `bytes` as `encoding` (Reopen with Encoding). A byte order mark of the chosen
    /// Unicode encoding is recognized either way, so the result says whether the file has one.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError::Invalid`] when the bytes are not valid in a Unicode `encoding`.
    /// Single-byte encodings accept any bytes.
    pub fn decode_exact(bytes: Vec<u8>, encoding: Self) -> Result<DecodedText, DecodeError> {
        if let Some(code_page) = encoding.single_byte() {
            return Ok(DecodedText::new(code_page.decode(&bytes), encoding));
        }
        if let Some(endian) = encoding.utf16() {
            let (bom_encoding, plain) = match endian {
                Endian::Little => (Self::Utf16Le, Self::Utf16LeNoBom),
                Endian::Big => (Self::Utf16Be, Self::Utf16BeNoBom),
            };
            let (body, actual) = bytes
                .strip_prefix(bom_encoding.bom())
                .map_or((bytes.as_slice(), plain), |body| (body, bom_encoding));
            return decode_utf16(body, endian)
                .map(|text| DecodedText::new(text, actual))
                .ok_or_else(|| DecodeError::Invalid(encoding.choice()));
        }
        let (bytes, actual) = if bytes.starts_with(UTF8_BOM) {
            let mut bytes = bytes;
            bytes.drain(..UTF8_BOM.len());
            (bytes, Self::Utf8Bom)
        } else {
            (bytes, Self::Utf8)
        };
        String::from_utf8(bytes)
            .map(|text| DecodedText::new(text, actual))
            .map_err(|_| DecodeError::Invalid(encoding))
    }

    /// Decodes `bytes` in this encoding for display (Git `HEAD` text, diffs), replacing invalid
    /// sequences with U+FFFD. This encoding's byte order mark is dropped from the start.
    #[must_use]
    pub fn decode_lossy(self, bytes: &[u8]) -> Cow<'_, str> {
        let body = bytes.strip_prefix(self.bom()).unwrap_or(bytes);
        if let Some(code_page) = self.single_byte() {
            return Cow::Owned(code_page.decode(body));
        }
        let Some(endian) = self.utf16() else {
            return String::from_utf8_lossy(body);
        };
        let (pairs, rest) = body.as_chunks::<2>();
        let mut text: String = char::decode_utf16(pairs.iter().map(|&pair| unit(pair, endian)))
            .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
        if !rest.is_empty() {
            text.push(char::REPLACEMENT_CHARACTER);
        }
        Cow::Owned(text)
    }

    /// Decodes bytes for display where losing a few bytes is acceptable (diffs): in `known`
    /// when the file is open in a tab, otherwise in the detected encoding. Bytes that look
    /// binary show as lossy UTF-8.
    #[must_use]
    pub fn decode_for_display(bytes: &[u8], known: Option<Self>) -> DecodedText {
        if let Some(encoding) = known {
            return DecodedText::new(encoding.decode_lossy(bytes).into_owned(), encoding);
        }
        Self::detect_and_decode(bytes.to_vec()).unwrap_or_else(|_| {
            DecodedText::new(String::from_utf8_lossy(bytes).into_owned(), Self::Utf8)
        })
    }

    /// Encodes `text` without a byte order mark (a patch or a fragment of a file).
    ///
    /// # Errors
    ///
    /// Returns the first character this encoding cannot represent.
    pub fn encode_fragment(self, text: &str) -> Result<Cow<'_, [u8]>, UnrepresentableChar> {
        if self.is_utf8() {
            return Ok(Cow::Borrowed(text.as_bytes()));
        }
        let mut encoder = TextEncoder::new(self);
        let mut out = Vec::with_capacity(text.len().saturating_mul(2));
        encoder.encode(text, &mut out)?;
        Ok(Cow::Owned(out))
    }

    /// Encodes a whole file: byte order mark and text.
    ///
    /// # Errors
    ///
    /// Returns the first character this encoding cannot represent.
    pub fn encode_file(self, text: &str) -> Result<Vec<u8>, UnrepresentableChar> {
        let mut bytes = self.bom().to_vec();
        bytes.extend_from_slice(&self.encode_fragment(text)?);
        Ok(bytes)
    }
}

/// How a text file's encoding is chosen when it is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OpenEncoding {
    /// Detect it from the bytes ([`TextEncoding::detect_and_decode`]).
    #[default]
    Detect,
    /// Reload a file that was open in this encoding ([`TextEncoding::decode_preferring`]).
    Prefer(TextEncoding),
    /// Read it in exactly this encoding ([`TextEncoding::decode_exact`]).
    Exact(TextEncoding),
}

impl OpenEncoding {
    /// Decodes a file's bytes as this choice says.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError`] when the bytes look binary or are invalid in the exact encoding.
    pub fn decode(self, bytes: Vec<u8>) -> Result<DecodedText, DecodeError> {
        match self {
            Self::Detect => TextEncoding::detect_and_decode(bytes),
            Self::Prefer(encoding) => TextEncoding::decode_preferring(bytes, encoding),
            Self::Exact(encoding) => TextEncoding::decode_exact(bytes, encoding),
        }
    }
}

impl fmt::Display for TextEncoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Text decoded from a file together with the encoding it was read in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedText {
    /// The decoded text, without byte order mark.
    pub text: String,
    /// The encoding to save the text in again.
    pub encoding: TextEncoding,
}

impl DecodedText {
    const fn new(text: String, encoding: TextEncoding) -> Self {
        Self { text, encoding }
    }
}

/// Why a file's bytes could not be opened as text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    /// The bytes look like a binary file (null bytes, many control characters).
    #[error("the file looks binary, not like text")]
    Binary,
    /// The bytes are not valid in the requested encoding.
    #[error("the file is not valid {0} text")]
    Invalid(TextEncoding),
}

/// A character that the target encoding cannot represent; saving stops instead of writing `?`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "{} on line {line} cannot be saved in {encoding}. Remove it or choose another encoding in the status bar",
    describe_char(*ch)
)]
pub struct UnrepresentableChar {
    /// The character.
    pub ch: char,
    /// 1-based line of its first occurrence.
    pub line: usize,
    /// The encoding the save was aimed at.
    pub encoding: TextEncoding,
}

impl UnrepresentableChar {
    /// Recovers the character from an I/O error produced by a streaming save.
    #[must_use]
    pub fn from_io(err: &io::Error) -> Option<Self> {
        err.get_ref()?.downcast_ref::<Self>().copied()
    }
}

/// `“€” (U+20AC)`, or only the code point for invisible characters.
fn describe_char(ch: char) -> String {
    let code = format!("U+{:04X}", u32::from(ch));
    if ch.is_control() || ch.is_whitespace() {
        code
    } else {
        format!("“{ch}” ({code})")
    }
}

/// Streams text into an encoding, remembering the line for error messages.
#[derive(Debug)]
pub(crate) struct TextEncoder {
    encoding: TextEncoding,
    /// Line feeds seen so far.
    line_feeds: usize,
}

impl TextEncoder {
    pub(crate) const fn new(encoding: TextEncoding) -> Self {
        Self {
            encoding,
            line_feeds: 0,
        }
    }

    /// Appends the encoded `text` (no byte order mark) to `out`.
    pub(crate) fn encode(
        &mut self,
        text: &str,
        out: &mut Vec<u8>,
    ) -> Result<(), UnrepresentableChar> {
        if self.encoding.is_utf8() {
            out.extend_from_slice(text.as_bytes());
            return Ok(());
        }
        if let Some(endian) = self.encoding.utf16() {
            let mut units = [0_u16; 2];
            for ch in text.chars() {
                for unit in ch.encode_utf16(&mut units) {
                    out.extend_from_slice(&match endian {
                        Endian::Little => unit.to_le_bytes(),
                        Endian::Big => unit.to_be_bytes(),
                    });
                }
            }
            return Ok(());
        }
        let Some(code_page) = self.encoding.single_byte() else {
            return Ok(());
        };
        for ch in text.chars() {
            if ch == '\n' {
                self.line_feeds = self.line_feeds.saturating_add(1);
            }
            let byte = code_page
                .encode_char(ch)
                .ok_or_else(|| UnrepresentableChar {
                    ch,
                    line: self.line_feeds.saturating_add(1),
                    encoding: self.encoding,
                })?;
            out.push(byte);
        }
        Ok(())
    }

    /// Encodes `text` into `writer`, reusing `buffer`. An unrepresentable character becomes an
    /// [`io::ErrorKind::InvalidData`] error that [`UnrepresentableChar::from_io`] recovers.
    pub(crate) fn write(
        &mut self,
        text: &str,
        buffer: &mut Vec<u8>,
        writer: &mut impl Write,
    ) -> io::Result<()> {
        buffer.clear();
        self.encode(text, buffer)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        writer.write_all(buffer)
    }
}

/// Decodes bytes that start with a byte order mark. Returns the bytes unchanged when there is no
/// mark, or when the rest is not valid in the encoding it names.
fn decode_with_bom(bytes: Vec<u8>) -> Result<DecodedText, Vec<u8>> {
    if let Some(body) = bytes.strip_prefix(UTF8_BOM) {
        if std::str::from_utf8(body).is_err() {
            return Err(bytes);
        }
        let mut bytes = bytes;
        bytes.drain(..UTF8_BOM.len());
        return String::from_utf8(bytes)
            .map(|text| DecodedText::new(text, TextEncoding::Utf8Bom))
            .map_err(std::string::FromUtf8Error::into_bytes);
    }
    for (encoding, endian) in [
        (TextEncoding::Utf16Le, Endian::Little),
        (TextEncoding::Utf16Be, Endian::Big),
    ] {
        if let Some(body) = bytes.strip_prefix(encoding.bom())
            && let Some(text) = decode_utf16(body, endian)
        {
            return Ok(DecodedText::new(text, encoding));
        }
    }
    Err(bytes)
}

/// Decodes bytes without byte order mark that clearly look like UTF-16 with mostly Latin text.
fn decode_guessed_utf16(bytes: &[u8]) -> Option<DecodedText> {
    let (endian, encoding) = match guess_utf16(bytes)? {
        Endian::Little => (Endian::Little, TextEncoding::Utf16LeNoBom),
        Endian::Big => (Endian::Big, TextEncoding::Utf16BeNoBom),
    };
    decode_utf16(bytes, endian).map(|text| DecodedText::new(text, encoding))
}

/// Guesses UTF-16 from where the null bytes sit: text in Latin scripts has a zero high byte in
/// almost every code unit and almost never a zero low byte.
fn guess_utf16(bytes: &[u8]) -> Option<Endian> {
    if bytes.len() < 4 || !bytes.len().is_multiple_of(2) {
        return None;
    }
    let sample = bytes.get(..SAMPLE_BYTES).unwrap_or(bytes);
    let (pairs, _) = sample.as_chunks::<2>();
    let (zero_first, zero_second) =
        pairs
            .iter()
            .fold((0_usize, 0_usize), |(first, second), &[low, high]| {
                (
                    first + usize::from(low == 0),
                    second + usize::from(high == 0),
                )
            });
    let total = pairs.len();
    let mostly = |count: usize| count.saturating_mul(10) >= total.saturating_mul(7);
    let rarely = |count: usize| count.saturating_mul(10) <= total;
    if mostly(zero_second) && rarely(zero_first) {
        Some(Endian::Little)
    } else if mostly(zero_first) && rarely(zero_second) {
        Some(Endian::Big)
    } else {
        None
    }
}

/// Decodes UTF-16 code units; `None` for an odd length or an unpaired surrogate.
fn decode_utf16(bytes: &[u8], endian: Endian) -> Option<String> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    char::decode_utf16(pairs.iter().map(|&pair| unit(pair, endian)))
        .collect::<Result<String, _>>()
        .ok()
}

const fn unit(pair: [u8; 2], endian: Endian) -> u16 {
    match endian {
        Endian::Little => u16::from_le_bytes(pair),
        Endian::Big => u16::from_be_bytes(pair),
    }
}

fn decode_single_byte(
    bytes: &[u8],
    code_page: SingleByte,
    encoding: TextEncoding,
) -> Result<DecodedText, DecodeError> {
    if looks_binary(bytes) {
        return Err(DecodeError::Binary);
    }
    Ok(DecodedText::new(code_page.decode(bytes), encoding))
}

/// Null bytes are valid UTF-8, but text that is not UTF-16 has at most a few. More than a quarter
/// of the bytes marks a zero-filled or sparse binary file.
fn mostly_nul(bytes: &[u8]) -> bool {
    let nuls = bytes
        .iter()
        .fold(0_usize, |count, &byte| count + usize::from(byte == 0));
    nuls.saturating_mul(4) > bytes.len()
}

/// Binary data has null bytes, or many control characters that text does not use.
fn looks_binary(bytes: &[u8]) -> bool {
    if bytes.contains(&0) {
        return true;
    }
    let sample = bytes.get(..SAMPLE_BYTES).unwrap_or(bytes);
    let controls = sample
        .iter()
        .filter(|&&byte| byte < 0x20 && !matches!(byte, b'\t' | b'\n' | b'\r' | 0x0C | 0x1B))
        .count();
    controls.saturating_mul(10) > sample.len()
}

#[cfg(test)]
mod tests;
