//! SDK for native CresoEdit extensions: the messages between CresoEdit and an extension process,
//! and the loops that serve them.
//!
//! Start with [`extension::run`] for commands and [`session::serve`] for views ([`ui`]), custom
//! editors ([`editors`]) and language tools ([`language`]). The crate README has a minimal
//! extension; the developer guide (`docs/extension-api.md` in the CresoEdit repository) covers
//! the manifest, every capability, packaging and publishing.
//!
//! # Compatibility
//!
//! - Sidebar protocol: [`protocol::VERSION`] (`1`). Bump only for breaking request/response
//!   changes; older add-ons that declare a lower `api_version` are rejected by the host.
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
//! - Catalog payload schema is `1` (see `docs/extension-catalog.md`). The published file name remains
//!   `catalog-v2.json`.
//! - General extension API: [`extension::VERSION`]. Additive changes keep the version.
//!   The API is stable under the N-1 rule: a breaking change raises the affected protocol
//!   version by one, and the host keeps one adapter for the previous version only.
//!   Each type of the general API notes the version it first appeared in
//!   (`Since API 1.`).
//!   The full policy is under "Compatibility" in `docs/extension-api.md`.
//! - Public structs and enums are `#[non_exhaustive]`, so new fields and variants come in minor
//!   releases. Build structs with `new` and the `with_…` methods, and match enums with a `_`
//!   arm. Variants the host sends (events, editor input) are non-exhaustive too and may gain
//!   fields; variants an extension builds keep theirs fixed. A few small value types that are
//!   complete by nature stay exhaustive (for example [`editors::Cell`] and
//!   [`language::Severity`]).

#![warn(missing_docs)]

#[macro_use]
mod macros;

pub mod dialog;
pub mod editors;
pub mod extension;
#[cfg(feature = "files")]
pub mod files;
pub mod language;
pub mod mcp;
pub mod protocol;
pub mod session;
pub mod settings;
pub mod targets;
#[cfg(feature = "testing")]
pub mod testing;
pub mod ui;

#[cfg(test)]
mod build_tests;

// Compiles the README's examples as doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
