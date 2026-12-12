//! Line reading for subprocess pipes that tolerates invalid UTF-8.
//!
//! `BufRead::lines` fails on a line that is not valid UTF-8, and readers that stop at the first
//! error treat such a line like the end of the stream: later output is lost and the pipe is no
//! longer drained. [`lossy_lines`] decodes each line lossily instead, so one stray byte only
//! shows up as `U+FFFD` in that line.

use std::io::{BufRead, BufReader, Read};

use tracing::debug;

/// Iterator over the lines of a reader, decoded lossily as UTF-8.
///
/// Lines end at `\n`; a trailing `\r` is removed as well, like `BufRead::lines`. The iterator
/// ends at end of stream or on the first read error.
pub(crate) struct LossyLines<R> {
    reader: R,
}

/// Reads `reader` line by line, replacing invalid UTF-8 with `U+FFFD` instead of stopping.
pub(crate) fn lossy_lines<R: Read>(reader: R) -> LossyLines<BufReader<R>> {
    LossyLines {
        reader: BufReader::new(reader),
    }
}

impl<R: BufRead> Iterator for LossyLines<R> {
    type Item = String;

    fn next(&mut self) -> Option<String> {
        // A fresh buffer per line: valid UTF-8 becomes the `String` without a copy, and one
        // huge line does not keep its allocation alive for the rest of the session.
        let mut buf = Vec::new();
        match self.reader.read_until(b'\n', &mut buf) {
            Ok(0) => return None,
            Ok(_) => {}
            Err(err) => {
                debug!(error = %err, "Stopped reading subprocess output");
                return None;
            }
        }
        if buf.last() == Some(&b'\n') {
            buf.pop();
            if buf.last() == Some(&b'\r') {
                buf.pop();
            }
        }
        Some(
            String::from_utf8(buf)
                .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned()),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use proptest::prelude::*;

    use super::*;

    #[test]
    fn keeps_reading_after_invalid_utf8() {
        let input = b"first\r\n\xff\xfe\nhalf \xe2\x82\nlast".as_slice();
        let lines: Vec<String> = lossy_lines(input).collect();
        assert_eq!(
            lines,
            ["first", "\u{fffd}\u{fffd}", "half \u{fffd}", "last"]
        );
    }

    #[test]
    fn keeps_empty_lines_and_ends_without_a_trailing_empty_line() {
        let lines: Vec<String> = lossy_lines(b"\n\r\nend\n".as_slice()).collect();
        assert_eq!(lines, ["", "", "end"]);
        assert_eq!(lossy_lines(io::empty()).count(), 0);
    }

    /// Returns one line and then a read error.
    struct FailsAfterOneLine(bool);

    impl Read for FailsAfterOneLine {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            if std::mem::replace(&mut self.0, true) {
                return Err(io::Error::other("broken pipe"));
            }
            let line = b"only\n";
            let len = line.len().min(out.len());
            out.get_mut(..len)
                .ok_or_else(|| io::Error::other("short buffer"))?
                .copy_from_slice(line.get(..len).unwrap_or_default());
            Ok(len)
        }
    }

    #[test]
    fn stops_on_read_errors() {
        let lines: Vec<String> = lossy_lines(FailsAfterOneLine(false)).collect();
        assert_eq!(lines, ["only"]);
    }

    proptest! {
        #[test]
        fn matches_std_lines_on_valid_utf8(text in "[a-z\u{e9}\u{4e16} \r\n]{0,64}") {
            let expected: Vec<String> =
                BufReader::new(text.as_bytes()).lines().collect::<Result<_, _>>()?;
            let lines: Vec<String> = lossy_lines(text.as_bytes()).collect();
            prop_assert_eq!(lines, expected);
        }
    }
}
