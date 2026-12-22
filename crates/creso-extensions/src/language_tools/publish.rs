//! Reports an extension sends on its own (`language.publish`), for example when a language
//! server found problems long after the edit that caused them.

use creso_extension_api::language::{PUBLISH_CAPABILITY, Report};

use super::{LanguageTools, checked};
use crate::session::{Notification, NotifySink};

/// A valid report for the newest text the extension received of a document, or for one shortly
/// before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    /// Host id of the document.
    pub document: u64,
    /// The revision the report was made for.
    pub revision: u64,
    /// What the extension found.
    pub report: Report,
}

impl LanguageTools {
    /// Routes notifications of the extension's sessions to `sink`. Set it before the first
    /// document opens. Hand them to [`Self::published`] in order with the other calls.
    pub fn on_notify(&self, sink: NotifySink) {
        self.state().sink = Some(sink);
    }

    /// Checks a notification. `None` when it is no report, its document is closed, it was made
    /// for a text long gone, or it is invalid; a wrong report never stops the extension.
    ///
    /// A report often crosses an edit, and the extension need not repeat it when its problems
    /// stay the same. So reports for the last few revisions count too; show them with
    /// [`super::DocumentDiagnostics::accept_late`].
    pub fn published(&self, notification: Notification) -> Option<Published> {
        if notification.method != PUBLISH_CAPABILITY {
            return None;
        }
        let handle = notification.handle?;
        let revision = notification.revision?;
        let (document, text) = {
            let state = self.state();
            let (&document, open) = state.documents.iter().find(|(_, open)| {
                // Every session counts its handles from 1.
                open.session.serial() == notification.session && open.handle.handle() == handle
            })?;
            let text = if open.revision == revision {
                &open.text
            } else {
                let earlier = open.earlier.iter().rev();
                earlier
                    .clone()
                    .find(|(known, _)| *known == revision)
                    .map(|(_, text)| text)?
            };
            (document, text.clone())
        };
        let report = self
            .parse::<Report>(notification.params)
            .and_then(|report| checked(report, &text))
            .inspect_err(|error| {
                tracing::debug!(extension = %self.key.extension_id, %error, "dropped a published report");
            })
            .ok()?;
        Some(Published {
            document,
            revision,
            report,
        })
    }
}
