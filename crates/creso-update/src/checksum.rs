//! SHA-256 checksums of release packages.
//!
//! Every package `NAME` of a release has a `NAME.sha256` file next to it, in the format of
//! `sha256sum`: the digest in hex, two spaces (or a space and `*`), and the file name.

use sha2::{Digest, Sha256};

/// A SHA-256 digest.
pub(crate) type Sha256Digest = [u8; 32];

/// Suffix of the checksum file of a package.
pub(crate) const CHECKSUM_SUFFIX: &str = ".sha256";

/// The digest that `text` (the content of a checksum file) lists for the file `name`.
pub(crate) fn digest_for(text: &str, name: &str) -> Option<Sha256Digest> {
    text.lines().find_map(|line| {
        let (hex, file) = line.trim().split_once(char::is_whitespace)?;
        let file = file.trim_start();
        let file = file.strip_prefix('*').unwrap_or(file);
        // A checksum made in another folder lists a path: compare the file name.
        let file = file.rsplit('/').next().unwrap_or(file);
        (file == name).then(|| parse_hex(hex)).flatten()
    })
}

fn parse_hex(hex: &str) -> Option<Sha256Digest> {
    let mut digest = [0_u8; 32];
    if hex.len() != digest.len() * 2 || !hex.is_ascii() {
        return None;
    }
    let (pairs, _) = hex.as_bytes().as_chunks::<2>();
    for (byte, pair) in digest.iter_mut().zip(pairs) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(digest)
}

/// Hashes a download while it is written.
#[derive(Default)]
pub(crate) struct Hasher(Sha256);

impl Hasher {
    pub(crate) fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    pub(crate) fn finish(self) -> Sha256Digest {
        self.0.finalize().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    #[test]
    fn reads_the_formats_sha256sum_writes() {
        let digest = Hasher::default().finish();
        for text in [
            format!("{EMPTY}  cresoedit_2.3.0_amd64.deb\n"),
            format!("{EMPTY} *cresoedit_2.3.0_amd64.deb\r\n"),
            format!(
                "{} dist/linux/cresoedit_2.3.0_amd64.deb",
                EMPTY.to_uppercase()
            ),
            format!("{EMPTY}  other.deb\n{EMPTY}  cresoedit_2.3.0_amd64.deb\n"),
        ] {
            assert_eq!(
                digest_for(&text, "cresoedit_2.3.0_amd64.deb"),
                Some(digest),
                "{text}"
            );
        }
    }

    #[test]
    fn a_checksum_for_another_file_or_a_broken_one_is_rejected() {
        for text in [
            String::new(),
            format!("{EMPTY}  other.deb"),
            EMPTY.to_owned(),
            format!("{}  a.deb", &EMPTY[..62]),
            format!("{}zz  a.deb", &EMPTY[..62]),
            String::from("a.deb"),
        ] {
            assert_eq!(digest_for(&text, "a.deb"), None, "{text}");
        }
    }

    #[test]
    fn hashes_in_pieces() {
        // SHA-256 of "abc".
        const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let mut hasher = Hasher::default();
        hasher.update(b"ab");
        hasher.update(b"c");
        assert_eq!(Some(hasher.finish()), parse_hex(ABC));
    }
}
