//! Connects the chats of `creso-chats` with the editor: their state lives in the globals of the
//! app, and their texts appear in the language of the interface.
#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "tests may block on files and processes"
    )
)]

#[macro_use]
extern crate creso_i18n;

mod about;
pub mod away;
pub mod chats;
pub mod editor;
#[cfg(any(test, feature = "test-support"))]
mod here;
mod link;
pub mod live_menu;
pub mod logic;
pub mod phone;
#[cfg(test)]
mod scenario_driver;
/// The scenarios of `creso-chats` once more, with the state in the editor.
#[cfg(test)]
#[path = "../../creso-chats/src/scenarios/mod.rs"]
mod scenarios;
mod shown;
pub mod targets;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod wording;
