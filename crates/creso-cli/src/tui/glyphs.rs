//! Characters that the font of the terminal may not have.

use std::sync::LazyLock;

/// Consolas, the font of the classic Windows console, lacks some characters and shows a box for
/// them. Windows Terminal says who it is.
static HAS_FEW: LazyLock<bool> =
    LazyLock::new(|| cfg!(windows) && std::env::var_os("WT_SESSION").is_none());

/// In front of the message box, a message of the user, and the chosen row of a list.
pub(super) fn mark() -> &'static str {
    if *HAS_FEW { "> " } else { "❯ " }
}

/// Turns while something works.
pub(super) fn spinner(tick: usize) -> &'static str {
    const DOTS: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
    const LINES: &[&str] = &["|", "/", "-", "\\"];
    let steps = if *HAS_FEW { LINES } else { DOTS };
    steps.get(tick % steps.len()).copied().unwrap_or("●")
}

/// A tool call that failed.
pub(super) fn failed() -> &'static str {
    if *HAS_FEW { "x" } else { "✗" }
}
