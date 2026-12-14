//! Wire types shared by CresoEdit and standalone add-ons.
//!
//! # Compatibility
//!
//! - Sidebar protocol: [`protocol::VERSION`] (`1`). Bump only for breaking request/response
//!   changes; older add-ons that declare a lower `api_version` are rejected by the host.
//! - Color provider protocol: [`color::VERSION`] (`2`). Same rule — host and add-on must agree.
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
//! - MCP servers ([`mcp`]) are started by an agent CLI, not by CresoEdit; the helper speaks the
//!   MCP stdio transport and needs no CresoEdit protocol version.
//! - Catalog payload schema is `1` (see `extensions/README.md`). The published file name remains
//!   `catalog-v2.json`.
//! - General extension API: [`extension::VERSION`]. Additive fields (behind `#[serde(default)]`),
//!   events and effects keep the version; a breaking change bumps it, and CresoEdit keeps an
//!   adapter for every older version it still supports, so extensions built for an older version
//!   keep working. Each type of the general API notes the version it first appeared in
//!   (`Since API 1.`).
//!   The full policy is under "Compatibility" in `docs/extension-api.md`.

#![warn(missing_docs)]

pub mod color;
pub mod dialog;
pub mod editors;
pub mod extension;
pub mod language;
pub mod mcp;
pub mod paged;
pub mod protocol;
pub mod session;
pub mod settings;
pub mod ui;
