//! Reconcile asynchronous language installation with open and restored tabs.
use super::{Document, LanguageId};
use crate::language_addons::Pack;

impl Document {
    /// Whether a language was selected manually, including an explicit plain-text override.
    pub const fn language_selected(&self) -> bool {
        self.language_choice.is_some()
    }

    pub(crate) fn backup_language(&self) -> String {
        match self.language {
            LanguageId::PlainText | LanguageId::Pack(_)
                if self.path().is_some() && !self.language_selected() =>
            {
                "auto".into()
            }
            LanguageId::Pack(pack) => format!("pack:{}", pack.spec().id),
            LanguageId::PlainText => self
                .language_choice
                .as_deref()
                .filter(|&key| key != LanguageId::PlainText.syntax_key())
                .map_or_else(
                    || self.language.display_name().to_owned(),
                    |key| format!("pack:{key}"),
                ),
            language => language.display_name().to_owned(),
        }
    }

    pub(crate) fn restore_pack(&mut self, key: String) {
        self.language_choice = Some(key.into_boxed_str());
        self.language = LanguageId::PlainText;
        self.refresh_pack_language();
    }

    /// Re-detect after a language install, update or removal. Never changes the text.
    /// Returns whether the language changed.
    pub fn refresh_pack_language(&mut self) -> bool {
        if !self.has_text || !matches!(self.language, LanguageId::PlainText | LanguageId::Pack(_)) {
            return false;
        }
        let next = if let Some(key) = self.language_choice.as_deref() {
            Pack::installed(key).map_or(LanguageId::PlainText, LanguageId::Pack)
        } else if let Some(path) = self.path() {
            LanguageId::from_path(path)
        } else if let LanguageId::Pack(pack) = self.language {
            self.language_choice = Some(pack.spec().id.into());
            Pack::installed(pack.spec().id).map_or(LanguageId::PlainText, LanguageId::Pack)
        } else {
            return false;
        };
        let changed = self.language != next;
        self.language = next;
        changed
    }
}
