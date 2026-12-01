//! Wire types shared by CresoEdit and standalone add-ons.
//!
//! # Compatibility
//!
//! - Sidebar protocol: [`protocol::VERSION`] (`1`). Bump only for breaking request/response
//!   changes; older add-ons that declare a lower `api_version` are rejected by the host.
//! - Color provider protocol: [`color::VERSION`] (`2`). Same rule — host and add-on must agree.
//! - Image tool protocol: [`image::VERSION`] (`2`). The editor also accepts crop-only API 1 add-ons.
//! - Catalog payload schema is `1` (see `extensions/README.md`). The published file name remains
//!   `catalog-v2.json`.
//! - After CresoEdit 1.0, treat this crate's public types as SemVer-stable for curated add-ons:
//!   additive fields may appear behind `#[serde(default)]`; removing or renaming fields requires
//!   a protocol version bump.

#![warn(missing_docs)]

pub mod color;
pub mod image;
pub mod protocol;
