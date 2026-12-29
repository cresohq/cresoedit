//! Lets the application react when its windows cannot be shown any more, to keep the user's work
//! and say what happened. The platform goes on or quits by itself, whatever the application does.

use crate::App;

/// Why the application's windows cannot be shown.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DisplayFailure {
    /// No graphics device draws the windows. The platform keeps trying to get one.
    Drawing(String),
    /// The connection to the display server ended. The application quits after this.
    Disconnected(String),
}

impl DisplayFailure {
    /// What went wrong, for the log.
    pub fn reason(&self) -> &str {
        match self {
            Self::Drawing(reason) | Self::Disconnected(reason) => reason,
        }
    }
}

impl App {
    /// Runs `callback` on a [`DisplayFailure`], in place of an earlier callback. The windows
    /// still exist, but nobody may see what they show. On [`DisplayFailure::Disconnected`], what
    /// has to be done must be done when the callback returns.
    ///
    /// macOS tells about no failures: its windows only come back when they can be drawn again.
    pub fn on_display_failure(&self, mut callback: impl FnMut(DisplayFailure, &mut App) + 'static) {
        let app = self.this.clone();
        self.platform
            .on_display_failure(Box::new(move |failure: DisplayFailure| {
                if let Some(app) = app.upgrade() {
                    callback(failure, &mut app.borrow_mut());
                }
            }));
    }
}
