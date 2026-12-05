//! [EditorConfig](https://editorconfig.org) support: parsing, glob matching, resolution of the
//! effective properties for a file, a per-directory cache, and the save-time text transforms.

mod cache;
mod glob;
mod parse;
mod resolve;
mod transform;

pub use cache::{EDITORCONFIG_FILE_NAME, EditorConfigCache, is_editorconfig_path};
pub use glob::Glob;
pub use parse::EditorConfigFile;
pub use resolve::{EditorConfigProperties, IndentStyle, Indentation, resolve_properties};
pub use transform::SaveTransforms;
