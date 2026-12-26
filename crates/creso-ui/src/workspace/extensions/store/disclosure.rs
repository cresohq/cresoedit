//! What an extension can do, in the words the trust dialog and the Extensions list show: its
//! capabilities (declared and implied), the features it adds, and that native code is not
//! sandboxed. Built from the manifest only when a dialog or an extension's details are shown.

use creso_extensions::addons::{AddonManifest, CapabilityReport, NOT_SANDBOXED, TrustChange};

/// One line of the disclosure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Line {
    pub(super) text: String,
    /// A capability the installed version did not have, or a declaration it dropped.
    pub(super) new: bool,
}

/// The two sections of the disclosure.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Disclosure {
    /// What it can do; empty for packages that are not native.
    pub(super) capabilities: Vec<Line>,
    /// What it adds to the editor.
    pub(super) contributions: Vec<String>,
    /// Whether it runs native code (adds the note that it is not sandboxed).
    pub(super) native: bool,
    /// Why replacing the installed version needs the user's trust again.
    pub(super) change: Option<TrustChange>,
}

impl Disclosure {
    /// The disclosure of `manifest`, marking what it adds compared with `installed`.
    pub(super) fn of(manifest: &AddonManifest, installed: Option<&AddonManifest>) -> Self {
        let report = manifest.capability_report();
        let added = installed.map(|installed| manifest.added_capabilities(installed));
        let change = installed.and_then(|installed| manifest.trust_change(installed));
        let mut capabilities: Vec<Line> = report
            .items()
            .iter()
            .map(|item| Line {
                text: item.describe(),
                new: added.as_ref().is_some_and(|added| added.contains(item)),
            })
            .collect();
        capabilities.extend(report.summary().map(|text| Line {
            text: text.to_owned(),
            new: change == Some(TrustChange::StopsDeclaring),
        }));
        Self {
            capabilities,
            contributions: manifest.contribution_lines(),
            native: !matches!(report, CapabilityReport::NotNative),
            change,
        }
    }

    /// Plain text for the native trust dialog, with new capabilities marked `NEW`.
    pub(super) fn text(&self) -> String {
        let mut text = String::new();
        if let Some(change) = self.change {
            text.push_str(change.message());
            text.push_str("\n\n");
        }
        if !self.capabilities.is_empty() {
            text.push_str(tr!("extensions.disclosure.what_it_can_do"));
            for line in &self.capabilities {
                text.push_str(if line.new {
                    tr!("extensions.disclosure.new")
                } else {
                    "• "
                });
                text.push_str(&line.text);
                text.push('\n');
            }
        }
        if !self.contributions.is_empty() {
            text.push_str(tr!("extensions.disclosure.what_it_adds"));
            for line in &self.contributions {
                text.push_str("• ");
                text.push_str(line);
                text.push('\n');
            }
        }
        if self.native {
            text.push('\n');
            text.push_str(NOT_SANDBOXED);
        }
        text.trim_end().to_owned()
    }
}

#[cfg(test)]
mod tests {
    use creso_extensions::addons::AddonManifest;

    use super::Disclosure;

    fn manifest(capabilities: &str) -> serde_json::Result<AddonManifest> {
        serde_json::from_str(&format!(
            r#"{{"id":"your-name.hello","name":"Hello","description":"","version":"1.2.0","api_version":1,"kind":"extension","commands":[{{"id":"hi","label":"Say Hi"}}]{capabilities}}}"#
        ))
    }

    #[test]
    fn lists_capabilities_contributions_and_the_sandbox_note() -> serde_json::Result<()> {
        let disclosure =
            Disclosure::of(&manifest(r#","capabilities":{"processes":["gh"]}"#)?, None);
        assert_eq!(
            disclosure.text(),
            "What it can do:\n• Starts other programs: gh\nWhat it adds:\n• Commands: Say Hi\n\n\
             Native extensions are not sandboxed: they run with your user permissions, and what \
             they declare is not enforced."
        );
        let undeclared = Disclosure::of(&manifest("")?, None);
        assert!(
            undeclared
                .text()
                .contains("Does not declare what else it can do.")
        );
        Ok(())
    }

    #[test]
    fn marks_capabilities_an_update_adds() -> serde_json::Result<()> {
        let installed = manifest(r#","capabilities":{"processes":["gh"]}"#)?;
        let update = manifest(r#","capabilities":{"processes":["gh"],"network":true}"#)?;
        let disclosure = Disclosure::of(&update, Some(&installed));
        assert!(disclosure.change.is_some());
        let text = disclosure.text();
        assert!(text.starts_with("This version can do more"));
        assert!(text.contains("• Starts other programs: gh\n"));
        assert!(text.contains("• NEW: Uses the network\n"));
        assert!(Disclosure::of(&installed, Some(&update)).change.is_none());
        // Dropping the declaration asks again and marks the closing line.
        let undeclared = manifest("")?;
        let dropped = Disclosure::of(&undeclared, Some(&installed));
        assert!(dropped.change.is_some());
        assert!(
            dropped
                .text()
                .contains("• NEW: Does not declare what else it can do.")
        );
        // A first declaration narrows what an undeclared version could do.
        assert!(
            Disclosure::of(&installed, Some(&undeclared))
                .change
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn packages_that_are_not_native_have_no_capabilities() -> serde_json::Result<()> {
        let mut editor = manifest("")?;
        editor.kind = creso_extensions::addons::AddonKind::Editor;
        let disclosure = Disclosure::of(&editor, None);
        assert_eq!(disclosure.capabilities, []);
        assert!(!disclosure.native);
        assert_eq!(disclosure.text(), "What it adds:\n• Commands: Say Hi");
        Ok(())
    }
}
