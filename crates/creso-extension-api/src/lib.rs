//! Wire types shared by CresoEdit and standalone add-ons.
//!
//! # Compatibility
//!
//! - Sidebar protocol: [`protocol::VERSION`] (`1`). Bump only for breaking request/response
//!   changes; older add-ons that declare a lower `api_version` are rejected by the host.
//! - Color provider protocol: [`color::VERSION`] (`2`). Same rule — host and add-on must agree.
//! - Image tool protocol: [`image::VERSION`] (`3`). The editor also accepts API 1 and 2 add-ons.
//! - Paged document protocol: [`paged::VERSION`] (`1`). One long-lived process per open document
//!   exchanges JSON lines with ids. New request types need a version bump; new optional fields
//!   follow the rule below.
//! - Session protocol: [`session::VERSION`] (`1`). One long-lived process per owner exchanges
//!   JSON lines with a capability handshake, request ids, deadlines and cancellation.
//! - Custom editors ([`editors`]), views ([`ui`]) and language tools ([`language`]) are
//!   capabilities of the session protocol;
//!   new optional fields follow the rule below.
//! - Extension settings ([`settings`]) travel as an optional `settings` object on the
//!   per-action [`extension::Envelope`] and the session handshake; hosts omit it for extensions
//!   without settings.
//! - Catalog payload schema is `1` (see `extensions/README.md`). The published file name remains
//!   `catalog-v2.json`.
//! - After CresoEdit 1.0, treat this crate's public types as SemVer-stable for curated add-ons:
//!   additive fields may appear behind `#[serde(default)]`; removing or renaming fields requires
//!   a protocol version bump.

#![warn(missing_docs)]

pub mod color;
pub mod dialog;
pub mod editors;
pub mod extension;
pub mod image;
pub mod language;
pub mod paged;
pub mod protocol;
pub mod session;
pub mod settings;
pub mod ui;
