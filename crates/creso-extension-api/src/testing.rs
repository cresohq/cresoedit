//! A host for tests (feature `testing`): starts an extension's program and speaks the session
//! protocol with it, as CresoEdit does.
//!
//! Unit tests of a [`crate::session::Service`] can call it directly or through
//! [`crate::session::serve_io`]. This host covers what they cannot: the real program with its
//! handshake, message limits, large replies in parts, files on disk, and unsaved edits that come
//! back after the process ended. Turn the feature on for tests only:
//!
//! ```toml
//! [dev-dependencies]
//! creso-extension-api = { version = "…", features = ["testing"] }
//! ```
//!
//! [`TestEditors`] opens files in a custom editor; put this in `tests/editor.rs` of your crate:
//!
//! ```no_run
//! use creso_extension_api::editors::{Input, Selection};
//! use creso_extension_api::testing::TestEditors;
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! // In your crate: env!("CARGO_BIN_EXE_my-extension")
//! let editors = TestEditors::new("target/debug/my-extension").with_recovery();
//! let (document, layout) = editors.open("grid", "data.csv")?;
//! assert!(!layout.dirty);
//! let effect = document.input(Input::text("a"), Selection::default(), 10)?;
//! assert_eq!(effect.dirty, Some(true));
//! document.save(None)?;
//! # Ok(())
//! # }
//! ```
//!
//! [`TestSession`] is the layer below, for views, language tools and commands: any request
//! method with any parameters. It panics nowhere; every failure is a [`TestError`].
//!
//! The host checks what CresoEdit checks before it accepts an answer, with the same size limits
//! and, for editors, the same deadlines. It does not limit memory or the rate of messages, and it
//! passes the test's whole environment on to the program.

mod editors;
mod error;
mod recovery;
mod session;
mod text;

pub use editors::{TestDocument, TestEditors, TestTile};
pub use error::TestError;
pub use recovery::TestRecovery;
pub use session::TestSession;
pub use text::{apply, validate_transaction};

#[cfg(test)]
mod tests;
