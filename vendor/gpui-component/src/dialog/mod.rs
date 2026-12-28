mod content;
mod dialog;
mod entrance;
mod footer;
mod title;

pub use content::DialogContent;
pub use dialog::*;
pub use entrance::DialogEntrance;
pub use footer::*;
pub use title::DialogTitle;

/// The key context of a dialog's content, nested inside the host's `Dialog` context.
///
/// The host binds Enter to `Confirm`. A control inside the content must get
/// Enter itself, as it already gets Space and pointer clicks, so this deeper
/// context leaves the key to the focused element. An Enter that element does
/// not act on reaches the host, which confirms then.
pub(crate) const CONTENT_CONTEXT: &str = "DialogContent";

pub(crate) fn init(cx: &mut gpui::App) {
    cx.bind_keys([gpui::KeyBinding::new(
        "enter",
        gpui::NoAction,
        Some(CONTENT_CONTEXT),
    )]);
}
