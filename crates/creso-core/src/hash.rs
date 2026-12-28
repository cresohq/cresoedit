//! FNV-1a hashes that are the same in every build and on every platform, for file names and ids.

/// Hash of no bytes, the start for [`fnv1a_with`].
pub const FNV1A_BASIS: u64 = 0xcbf2_9ce4_8422_2325;

/// 64-bit FNV-1a hash of `bytes`.
#[must_use]
pub fn fnv1a(bytes: &[u8]) -> u64 {
    fnv1a_with(FNV1A_BASIS, bytes)
}

/// Folds `bytes` into the FNV-1a hash `hash`, so a text in chunks hashes like the whole text.
#[must_use]
pub fn fnv1a_with(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::{FNV1A_BASIS, fnv1a, fnv1a_with};

    #[test]
    fn hashes_match_the_published_values_in_any_split() {
        assert_eq!(fnv1a(b""), FNV1A_BASIS);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
        assert_eq!(fnv1a_with(fnv1a(b"foo"), b"bar"), fnv1a(b"foobar"));
    }
}
