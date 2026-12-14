//! Answers to the terminal status queries programs send to find out about the terminal.
//!
//! Interactive prompts (for example `gh secret set`) ask for the cursor position with
//! `CSI 6 n` and block until the reply arrives on their standard input. `vt100` forwards these
//! queries to `Callbacks::unhandled_csi` at the exact point in the output where they occur, so
//! the cursor already reflects every movement that came before them in the same chunk.

/// Primary Device Attributes reply: a VT220 with ANSI color.
const PRIMARY_DEVICE_ATTRIBUTES: &str = "\x1b[?62;22c";
/// Secondary Device Attributes reply: terminal type, firmware version, and ROM cartridge `0`.
const SECONDARY_DEVICE_ATTRIBUTES: &str = "\x1b[>0;0;0c";
/// Device Status Report reply: "terminal OK".
const DEVICE_STATUS_OK: &str = "\x1b[0n";

/// Returns the bytes a terminal sends back for the CSI query `i1 i2 params c`, or `None` when
/// the sequence is not a query this emulator answers.
///
/// Handles the Cursor Position Report (`CSI 6 n`, `CSI ? 6 n`), the Device Status Report
/// (`CSI 5 n`), and the Primary (`CSI c`, `CSI 0 c`) and Secondary (`CSI > c`, `CSI > 0 c`)
/// Device Attributes. Cursor positions are 1-based, as the program expects.
pub(super) fn csi_reply(
    screen: &vt100::Screen,
    i1: Option<u8>,
    i2: Option<u8>,
    params: &[&[u16]],
    c: char,
) -> Option<String> {
    if i2.is_some() || params.len() > 1 {
        return None;
    }
    let param = match params.first() {
        None | Some([]) => 0,
        Some([value]) => *value,
        Some(_) => return None,
    };
    match (i1, c, param) {
        (None, 'n', 6) => Some(cursor_position_report(screen, "")),
        (Some(b'?'), 'n', 6) => Some(cursor_position_report(screen, "?")),
        (None, 'n', 5) => Some(DEVICE_STATUS_OK.to_owned()),
        (None, 'c', 0) => Some(PRIMARY_DEVICE_ATTRIBUTES.to_owned()),
        (Some(b'>'), 'c', 0) => Some(SECONDARY_DEVICE_ATTRIBUTES.to_owned()),
        _ => None,
    }
}

/// Builds `ESC [ <marker> <row> ; <col> R` from the cursor position (1-based).
///
/// The column is clamped to the last column: after printing into it, the cursor waits there
/// for the next character to wrap, and other terminals report that last column too.
///
/// Note: `vt100` does not expose origin mode (`DECOM`) or scroll margins, so the reported row
/// is always grid-absolute rather than relative to a scroll region.
fn cursor_position_report(screen: &vt100::Screen, marker: &str) -> String {
    let (row, col) = screen.cursor_position();
    let (_, cols) = screen.size();
    let col = col.min(cols.get().saturating_sub(1));
    format!(
        "\x1b[{marker}{};{}R",
        u32::from(row) + 1,
        u32::from(col) + 1
    )
}

#[cfg(test)]
mod tests;
