//! Whether this process runs without a console: the Windows package's `cresoedit.exe` is the
//! console program with only the subsystem field of its PE header changed, so the field of the
//! running executable tells the two apart.

use std::io::Read as _;
use std::sync::OnceLock;

/// `IMAGE_SUBSYSTEM_WINDOWS_GUI`.
const GUI: u16 = 2;
/// The DOS header, the PE signature, the file header, and the optional header up to the
/// subsystem field fit well within this many bytes.
const HEADER_BYTES: u64 = 4096;

/// Whether the running executable was built for the Windows subsystem (no console). Read once.
pub(super) fn runs_without_console() -> bool {
    static WITHOUT: OnceLock<bool> = OnceLock::new();
    *WITHOUT.get_or_init(|| {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        let mut header = Vec::new();
        let read = std::fs::File::open(exe)
            .and_then(|file| file.take(HEADER_BYTES).read_to_end(&mut header));
        read.is_ok() && subsystem(&header) == Some(GUI)
    })
}

/// The subsystem field of a PE32+ image's optional header.
fn subsystem(header: &[u8]) -> Option<u16> {
    let u16_at = |offset: usize| {
        let bytes = header.get(offset..offset.checked_add(2)?)?;
        Some(u16::from_le_bytes(bytes.try_into().ok()?))
    };
    if header.get(..2)? != b"MZ" {
        return None;
    }
    let pe = usize::try_from(u32::from_le_bytes(header.get(0x3c..0x40)?.try_into().ok()?)).ok()?;
    if header.get(pe..pe.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let optional = pe.checked_add(24)?;
    // PE32+ (64-bit images).
    if u16_at(optional)? != 0x20b {
        return None;
    }
    u16_at(optional.checked_add(68)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal PE32+ header with the given subsystem.
    fn header(subsystem: u16) -> Vec<u8> {
        let mut bytes = vec![0_u8; 512];
        bytes.splice(0..2, *b"MZ");
        bytes.splice(0x3c..0x40, 0x80_u32.to_le_bytes());
        bytes.splice(0x80..0x84, *b"PE\0\0");
        bytes.splice(0x98..0x9a, 0x20b_u16.to_le_bytes());
        bytes.splice(0x98 + 68..0x98 + 70, subsystem.to_le_bytes());
        bytes
    }

    #[test]
    fn reads_the_subsystem_of_a_pe_header() {
        assert_eq!(subsystem(&header(2)), Some(GUI));
        assert_eq!(subsystem(&header(3)), Some(3));
    }

    #[test]
    fn other_files_have_no_subsystem() {
        let mut pe32 = header(2);
        pe32.splice(0x98..0x9a, 0x10b_u16.to_le_bytes());
        let mut cut = header(2);
        cut.truncate(0x99);
        let mut moved = header(2);
        moved.splice(0x3c..0x40, 0xffff_u32.to_le_bytes());
        for bytes in [Vec::new(), b"#!/bin/sh".to_vec(), pe32, moved, cut] {
            assert_eq!(subsystem(&bytes), None);
        }
    }

    #[test]
    fn the_test_binary_has_a_console() {
        assert!(!runs_without_console());
    }
}
