//! The sidebar panel for an extension view of kind `panel`.
//!
//! The extension's model supplies the header actions, paginated search results, details, and form.
//!
//! The panel is its own entity and never reads the workspace: the workspace pushes the newest
//! model with [`ExtensionPanel::set_state`], and the panel talks to the extension itself. It is
//! created when the user opens the panel and does nothing while the panel is hidden.

mod model;
mod render;
mod view;

pub use view::{ExtensionPanel, Output, PanelState};
