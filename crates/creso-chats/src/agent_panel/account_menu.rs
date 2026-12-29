//! What a chat's account menu offers, shared by the desktop menu and the Remote Companion.
//!
//! The menu lists the accounts of the chat's provider, and for Claude Code accounts the choice
//! between the account's sign-in and the stored API key. Whether a key is stored is cached in
//! [`StoredApiKeyStatus`]: menus read the cache and never the credential store, which is only
//! read off the UI thread.

use crate::context::{Cx, ReadCx};
pub use creso_chats_client::account_menu::{
    ApiKeyMenu, chat_api_key_mode, offers_api_key, profile_chip_label,
};

/// Whether an API key is stored for Claude Code, as last read; `None` until read.
#[derive(Debug, Default)]
pub struct StoredApiKeyStatus(Option<bool>);

impl StoredApiKeyStatus {
    /// The last read result, or `None` when the store was not read yet.
    #[must_use]
    pub fn get(cx: &ReadCx<'_>) -> Option<bool> {
        cx.try_global::<Self>().and_then(|status| status.0)
    }

    /// Records the result of a read or write of the stored key. Leaves the global untouched
    /// when nothing changed.
    pub fn record(stored: bool, cx: &mut Cx<'_>) {
        if Self::get(cx) != Some(stored) {
            cx.set_global(Self(Some(stored)));
        }
    }
}
