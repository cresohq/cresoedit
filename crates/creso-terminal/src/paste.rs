//! Turns pasted text into the bytes a terminal sends to the running program.

/// Sent before pasted text while the program has bracketed paste mode on (`CSI ?2004h`).
pub const BRACKETED_PASTE_START: &[u8] = b"\x1b[200~";
/// Sent after pasted text while the program has bracketed paste mode on.
pub const BRACKETED_PASTE_END: &[u8] = b"\x1b[201~";

/// Encodes `text` for writing to the PTY the way other terminals paste.
///
/// Line breaks (`\r\n`, `\n`, lone `\r`) become carriage returns, so a pasted line reaches
/// the program as if Enter had been typed. With `bracketed` (the program turned on bracketed
/// paste), the text is wrapped in `ESC[200~` … `ESC[201~` so shells put it on the command line
/// without running it and TUIs receive it as one paste. In that mode `ESC` and the 8-bit `CSI`
/// (`U+009B`) are removed from the text, so the clipboard cannot end the bracket early or smuggle
/// in other escape sequences.
///
/// Returns an empty vector for empty text, so nothing is sent.
pub fn encode_paste(text: &str, bracketed: bool) -> Vec<u8> {
    if text.is_empty() {
        return Vec::new();
    }
    let extra = if bracketed {
        BRACKETED_PASTE_START.len() + BRACKETED_PASTE_END.len()
    } else {
        0
    };
    let mut out = Vec::with_capacity(text.len() + extra);
    if bracketed {
        out.extend_from_slice(BRACKETED_PASTE_START);
    }
    let mut chars = text.chars().peekable();
    let mut utf8 = [0_u8; 4];
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(b'\r');
            }
            '\n' => out.push(b'\r'),
            '\u{1b}' | '\u{9b}' if bracketed => {}
            _ => out.extend_from_slice(ch.encode_utf8(&mut utf8).as_bytes()),
        }
    }
    if bracketed {
        out.extend_from_slice(BRACKETED_PASTE_END);
    }
    out
}

#[cfg(test)]
mod tests;
