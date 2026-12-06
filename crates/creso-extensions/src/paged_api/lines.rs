//! Capped JSON-lines reading for a long-lived extension process.

use std::io::{self, BufRead, Read as _};

/// One line read from the extension, or why reading stopped.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Line {
    /// A complete line without its terminator.
    Complete(Vec<u8>),
    /// The line exceeded the limit before its terminator.
    TooLong,
}

/// Reads one `\n`-terminated line of at most `max` bytes (without the terminator).
///
/// Returns `Ok(None)` at end of input. A final line without a terminator still counts.
pub(super) fn read_line(reader: &mut impl BufRead, max: usize) -> io::Result<Option<Line>> {
    let mut line = Vec::new();
    let limit = u64::try_from(max).unwrap_or(u64::MAX).saturating_add(1);
    reader.take(limit).read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Ok(None);
    }
    if line.last() == Some(&b'\n') {
        line.pop();
        return Ok(Some(Line::Complete(line)));
    }
    if line.len() > max {
        return Ok(Some(Line::TooLong));
    }
    Ok(Some(Line::Complete(line)))
}

/// Keeps the first `max` bytes of a stream and discards the rest until end of input.
pub(super) fn drain_keeping_head(mut reader: impl io::Read, max: usize) -> Vec<u8> {
    let mut head = Vec::new();
    let limit = u64::try_from(max).unwrap_or(u64::MAX);
    if (&mut reader).take(limit).read_to_end(&mut head).is_err() {
        return head;
    }
    let _ = io::copy(&mut reader, &mut io::sink());
    head
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn reads_lines_and_rejects_oversized_ones() -> io::Result<()> {
        let mut input = Cursor::new(b"{\"a\":1}\nlong-line\nlast".to_vec());
        assert_eq!(
            read_line(&mut input, 9)?,
            Some(Line::Complete(b"{\"a\":1}".to_vec()))
        );
        assert_eq!(
            read_line(&mut input, 9)?,
            Some(Line::Complete(b"long-line".to_vec()))
        );
        assert_eq!(
            read_line(&mut input, 9)?,
            Some(Line::Complete(b"last".to_vec()))
        );
        assert_eq!(read_line(&mut input, 9)?, None);
        let mut long = Cursor::new(b"0123456789\n".to_vec());
        assert_eq!(read_line(&mut long, 9)?, Some(Line::TooLong));
        Ok(())
    }

    #[test]
    fn draining_keeps_only_the_head() {
        let data = vec![b'x'; 10_000];
        assert_eq!(drain_keeping_head(Cursor::new(data), 4096).len(), 4096);
        assert_eq!(drain_keeping_head(Cursor::new(b"ok".to_vec()), 4096), b"ok");
    }
}
