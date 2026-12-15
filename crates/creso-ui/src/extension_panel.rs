//! The sidebar panel of an extension view of kind `panel`: a header with actions, a searchable
//! list fetched page by page, a detail section and a form, drawn from the bounded model that
//! the extension returns.
//!
//! The panel is its own entity and never reads the workspace: the workspace pushes the newest
//! model with [`ExtensionPanel::set_state`], and the panel talks to the extension itself. It is
//! created when the user opens the panel and does nothing while the panel is hidden.

mod model;
mod render;
mod view;

pub(crate) use view::{ExtensionPanel, Output, PanelState};
