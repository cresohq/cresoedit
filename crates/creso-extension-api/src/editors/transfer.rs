//! Ordered chunks of a single JSON reply. Keep one pending reply per document.
use serde::{Deserialize, Serialize};

/// Maximum encoded size of one edit effect.
pub const LIMIT: usize = 64 * 1024 * 1024;
/// JSON text escaped a second time still fits the session envelope.
const SIZE: usize = 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
/// A fragment of serialized JSON.
#[non_exhaustive]
pub struct Part {
    /// Offset in the complete response.
    pub offset: usize,
    /// Expected length in bytes.
    pub total: usize,
    /// UTF-8 fragment.
    pub chunk: String,
}

/// Read a fragment starting at offset.
/// # Errors
/// Returns an error outside the transfer or at a split codepoint.
pub fn part(json: &str, offset: usize) -> Result<Part, &'static str> {
    if offset >= json.len() || json.len() > LIMIT {
        return Err("Invalid editor reply size");
    }
    let end = json.floor_char_boundary(offset + SIZE);
    let chunk = json
        .get(offset..end)
        .ok_or("Invalid editor chunk offset")?
        .to_owned();
    Ok(Part {
        offset,
        total: json.len(),
        chunk,
    })
}

/// An incomplete response has no usable result.
#[derive(Debug, Default)]
pub struct Receiver {
    total: Option<usize>,
    data: String,
}
impl Receiver {
    /// Offset to request next.
    pub const fn offset(&self) -> usize {
        self.data.len()
    }
    /// Append the next ordered part, returning JSON only after the final byte.
    /// # Errors
    /// Discard this receiver on any inconsistency.
    pub fn push(&mut self, part: Part) -> Result<Option<String>, &'static str> {
        let end = self.data.len().saturating_add(part.chunk.len());
        if part.total > LIMIT
            || part.offset != self.data.len()
            || end > part.total
            || part.chunk.is_empty()
            || part.chunk.len() > SIZE
            || (end < part.total && part.chunk.len() < SIZE - 3)
            || *self.total.get_or_insert(part.total) != part.total
        {
            return Err("Invalid editor chunk sequence");
        }
        if self.data.is_empty() {
            self.data = part.chunk;
        } else {
            self.data.push_str(&part.chunk);
        }
        Ok((end == part.total).then(|| std::mem::take(&mut self.data)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_gaps_duplicates_and_size_changes() -> Result<(), &'static str> {
        let s = "a".repeat(SIZE + 9);
        let mut r = Receiver::default();
        assert!(r.push(part(&s, SIZE)?).is_err());
        assert!(r.push(part(&s, 0)?)?.is_none());
        assert!(r.push(part(&s, 0)?).is_err());
        let mut next = part(&s, SIZE)?;
        next.total += 1;
        assert!(r.push(next).is_err());
        let mut large = part(&s, 0)?;
        large.total = LIMIT + 1;
        assert!(Receiver::default().push(large).is_err());
        Ok(())
    }
}
