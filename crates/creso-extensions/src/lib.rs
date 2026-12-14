//! Add-on packages, the sandboxed editor API and the local native provider protocol.

pub mod addons;
pub mod color_api;
pub mod editor_api;
pub mod editors;
pub mod environment;
mod host;
pub mod language_tools;
pub(crate) mod lines;
pub mod logs;
mod native_binary;
pub mod session;
mod spawn;
pub mod views;
pub use creso_extension_api::protocol;
pub use creso_extension_api::ui;

pub use host::{Catalog, Extension, ExtensionError, ExtensionIcon, ExtensionStore};
#[cfg(feature = "test-support")]
pub use native_binary::extract_executables_into;
