//! Package manifest (`extension.toml`) types and validation.

use std::collections::HashSet;

use creso_extension_api::paged::DocumentFormat;
use semver::Version;
use serde::Deserialize;

use super::{
    AddonError, COLOR_PICKER, EDIT_COLOR, GITHUB_STARS, HEX_EDITOR, JOPLIN, LANGUAGE_PREFIX,
    TABLES, host_platform, valid_id, valid_platform, valid_segment,
};
use crate::{color_api, editor_api};

/// Longest `credential_help` text in UTF-8 bytes.
const MAX_CREDENTIAL_HELP: usize = 512;

/// Default package limit.
pub(super) const MAX_PACKAGE: usize = 4 * 1024 * 1024;
/// Limit for extensions that can link a document engine statically.
pub(super) const MAX_PAGED_PACKAGE: usize = 32 * 1024 * 1024;

/// Supported add-on entry points.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum AddonKind {
    /// A native executable with one or more declarative contributions.
    Extension,
    /// A sandboxed WebAssembly editor plugin.
    Editor,
    /// Standalone native color provider.
    ColorPicker,
    /// A native tool for rectangular selections in the image preview.
    ImageTool,
    /// Native document provider using the local extension protocol.
    DocumentProvider,
    /// Tree-sitter grammars and highlighting queries.
    Language,
    /// Native viewer for paged documents such as PDF, one process per open document.
    PagedDocument,
    /// Retired: early Hex Editor packages that turned on a hex editor built into the editor.
    /// The Hex Editor is now an [`Self::Extension`] with a custom editor; these packages load as
    /// [`Incompatibility::Retired`].
    HexEditor,
    /// Retired manifest-only package. Modern versions use two custom editors.
    Tables,
    /// Retired: early GitHub Stars packages that turned on a star count built into the editor.
    /// GitHub Stars is now an [`Self::Extension`]; these packages load as [`Incompatibility::Retired`].
    GithubStars,
}

impl AddonKind {
    /// Whether the package runs a native process with the user's permissions.
    pub const fn is_native(self) -> bool {
        matches!(
            self,
            Self::ColorPicker
                | Self::DocumentProvider
                | Self::ImageTool
                | Self::PagedDocument
                | Self::Extension
        )
    }

    /// Largest package archive accepted for this kind.
    pub const fn max_package(self) -> usize {
        match self {
            Self::PagedDocument | Self::Extension => MAX_PAGED_PACKAGE,
            _ => MAX_PACKAGE,
        }
    }
}

/// Why a package cannot be installed on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Incompatibility {
    /// The package needs a different editor API.
    Api,
    /// The package was built for another OS or architecture.
    Platform,
    /// The package uses a kind this editor no longer runs; a newer version replaces it.
    Retired,
}

impl Incompatibility {
    /// Short explanation shown in place of the Install button.
    pub const fn message(self) -> &'static str {
        match self {
            Self::Api => "Requires a different add-on API.",
            Self::Platform => "Not available on this platform.",
            Self::Retired => "Replaced by a newer version.",
        }
    }
}

/// Access granted when the user invokes a contributed command.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum EditorAccess {
    /// The plugin receives the command ID only.
    #[default]
    None,
    /// The plugin receives the active selection and language.
    ReadSelection,
    /// The plugin can also propose replacing that selection.
    EditSelection,
}

/// A command exposed in the editor UI.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct AddonCommand {
    /// Selection access for this native command only. Defaults to no access.
    pub access: Option<EditorAccess>,
    /// Optional status bar button invoking this command.
    pub status_label: Option<String>,
    /// Command ID local to the add-on.
    pub id: String,
    /// Label shown in the editor UI.
    pub label: String,
    /// Interaction requested by an API 2 image tool. Defaults to rectangular selection.
    pub image_mode: Option<crate::image_api::ImageMode>,
    /// Whether this image command receives annotations (API 3).
    #[serde(default)]
    pub image_annotations: bool,
    /// Context menus that list the command (`kind = "extension"`).
    #[serde(default)]
    pub menus: Vec<super::command_menus::MenuLocation>,
    /// Conditions that must all hold for the command to show (`kind = "extension"`).
    #[serde(default)]
    pub when: Vec<String>,
    /// Default shortcut, for example `cmd-shift-m` (`kind = "extension"`).
    pub keybinding: Option<String>,
}

impl AddonCommand {
    /// Input to collect in the image viewer.
    pub fn image_interaction(&self) -> crate::image_api::ImageMode {
        if self.image_annotations {
            crate::image_api::ImageMode::Annotate
        } else {
            self.image_mode.unwrap_or_default()
        }
    }
}

/// Metadata embedded in each archive and included in the authenticated catalog.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct AddonManifest {
    /// Opt in to the document sidebar, with a placeholder for its search box.
    pub document_search: Option<String>,
    /// Icon of the document sidebar (`kind = "extension"` with `document_search`).
    #[serde(default)]
    pub document_icon: Option<crate::ExtensionIcon>,
    /// How to get the credential the document sidebar needs. When set, CresoEdit asks for it,
    /// stores it, and sends it with every document request (`kind = "extension"`).
    #[serde(default)]
    pub credential_help: Option<String>,
    /// Publisher-qualified identifier, for example `creso.color-picker`.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Short package description.
    pub description: String,
    /// Independent package version.
    pub version: Version,
    /// Required editor API version.
    pub api_version: u32,
    /// Entry point used to activate the add-on.
    pub kind: AddonKind,
    /// Required OS and architecture for a native executable.
    pub platform: Option<String>,
    /// Editor access requested by commands.
    #[serde(default)]
    pub editor_access: EditorAccess,
    /// Commands contributed by an editor plugin.
    #[serde(default)]
    pub commands: Vec<AddonCommand>,
    /// File formats advertised by an image tool.
    #[serde(default)]
    pub image_formats: Vec<crate::image_api::RasterFormat>,
    /// File formats claimed by a paged-document extension.
    #[serde(default)]
    pub document_formats: Vec<DocumentFormat>,
    /// Status items and sidebar trees filled by a session (`ui.views`).
    #[serde(default)]
    pub views: Vec<crate::views::ViewContribution>,
    /// Event topics the views receive.
    #[serde(default)]
    pub events: Vec<creso_extension_api::ui::Topic>,
    /// File tabs the extension draws (`kind = "extension"`).
    #[serde(default)]
    pub editors: Vec<crate::editors::EditorContribution>,
    /// Linters and similar tools that follow open files (`kind = "extension"`).
    #[serde(default)]
    pub language_tools: Vec<crate::language_tools::LanguageToolContribution>,
    /// Environment variables the extension's processes receive (`kind = "extension"`).
    #[serde(default)]
    pub environment: Vec<String>,
    /// Settings users change under Settings → Extensions (`kind = "extension"`).
    #[serde(default)]
    pub settings: Vec<super::settings::SettingContribution>,
    /// Executable a development folder runs, relative to the folder, for example
    /// `target/debug/my-extension`. Packages ignore it.
    #[serde(default)]
    pub dev_binary: Option<String>,
}

impl AddonManifest {
    /// Strongest requested selection permission for the installation disclosure.
    pub fn maximum_access(&self) -> EditorAccess {
        self.commands
            .iter()
            .filter_map(|command| command.access)
            .fold(self.editor_access, |current, access| {
                match (current, access) {
                    (EditorAccess::EditSelection, _) | (_, EditorAccess::EditSelection) => {
                        EditorAccess::EditSelection
                    }
                    (EditorAccess::ReadSelection, _) | (_, EditorAccess::ReadSelection) => {
                        EditorAccess::ReadSelection
                    }
                    _ => EditorAccess::None,
                }
            })
    }

    /// Whether this package can be loaded by the current editor API.
    pub fn compatible(&self) -> bool {
        self.incompatibility().is_none()
    }

    /// Why this package cannot be installed here, or `None` when it can.
    pub fn incompatibility(&self) -> Option<Incompatibility> {
        if matches!(
            self.kind,
            AddonKind::GithubStars
                | AddonKind::HexEditor
                | AddonKind::Tables
                | AddonKind::DocumentProvider
        ) {
            Some(Incompatibility::Retired)
        } else if !self.supports_api() {
            Some(Incompatibility::Api)
        } else if self
            .platform
            .as_ref()
            .is_some_and(|platform| *platform != host_platform())
        {
            Some(Incompatibility::Platform)
        } else {
            None
        }
    }

    pub(super) fn check_compatibility(&self) -> Result<(), AddonError> {
        match self.incompatibility() {
            Some(Incompatibility::Api) => Err(AddonError::Incompatible(self.api_version)),
            Some(Incompatibility::Platform) => Err(AddonError::Platform),
            Some(Incompatibility::Retired) => Err(AddonError::Retired),
            None => Ok(()),
        }
    }

    /// Whether both are paged-document extensions that claim a common format.
    pub(super) fn shares_document_format(&self, other: &Self) -> Option<DocumentFormat> {
        if self.kind != AddonKind::PagedDocument || other.kind != AddonKind::PagedDocument {
            return None;
        }
        self.document_formats
            .iter()
            .copied()
            .find(|format| other.document_formats.contains(format))
    }

    pub(super) const fn supports_api(&self) -> bool {
        self.api_version == self.expected_api()
            || (matches!(self.kind, AddonKind::ImageTool) && matches!(self.api_version, 1 | 2))
    }

    const fn expected_api(&self) -> u32 {
        match self.kind {
            AddonKind::Editor => editor_api::VERSION,
            AddonKind::Extension => creso_extension_api::extension::VERSION,
            AddonKind::ColorPicker => color_api::VERSION,
            AddonKind::ImageTool => crate::image_api::VERSION,
            // Retired kinds are never supported again; `incompatibility` reports them.
            AddonKind::Language
            | AddonKind::GithubStars
            | AddonKind::HexEditor
            | AddonKind::Tables => 1,
            AddonKind::DocumentProvider => crate::protocol::VERSION,
            AddonKind::PagedDocument => creso_extension_api::paged::VERSION,
        }
    }

    fn validate_image_modes(&self) -> Result<(), AddonError> {
        if (self.kind != AddonKind::ImageTool || self.api_version < 2)
            && self
                .commands
                .iter()
                .any(|command| command.image_mode.is_some())
        {
            return Err(AddonError::Invalid("image modes require image tool API 2"));
        }
        if self
            .commands
            .iter()
            .any(|command| command.image_annotations)
        {
            if self.kind != AddonKind::ImageTool || self.api_version < 3 {
                return Err(AddonError::Invalid("annotations require image tool API 3"));
            }
            if self
                .commands
                .iter()
                .any(|command| command.image_annotations && command.image_mode.is_some())
            {
                return Err(AddonError::Invalid(
                    "an image command can only request one input mode",
                ));
            }
        }
        Ok(())
    }

    fn validate_document_formats(&self) -> Result<(), AddonError> {
        if self.kind != AddonKind::PagedDocument {
            return if self.document_formats.is_empty() {
                Ok(())
            } else {
                Err(AddonError::Invalid(
                    "document formats require a paged-document extension",
                ))
            };
        }
        if self
            .platform
            .as_ref()
            .is_none_or(|platform| !valid_platform(platform))
            || !self.commands.is_empty()
            || self.document_formats.is_empty()
            || has_duplicates(&self.document_formats)
            || self.editor_access != EditorAccess::None
        {
            return Err(AddonError::Invalid("invalid paged-document extension"));
        }
        Ok(())
    }

    /// Kinds whose IDs are fixed (or prefixed) must use them, and only they may.
    fn validate_reserved_ids(&self) -> Result<(), AddonError> {
        if (self.kind == AddonKind::Language) != self.id.starts_with(LANGUAGE_PREFIX) {
            return Err(AddonError::Invalid("invalid language extension ID"));
        }
        // Joplin is now a regular extension with the same ID.
        if self.kind == AddonKind::DocumentProvider && self.id != JOPLIN {
            return Err(AddonError::Invalid("invalid document provider ID"));
        }
        // The current Hex Editor package is a regular extension with the same ID.
        if self.kind == AddonKind::HexEditor && self.id != HEX_EDITOR {
            return Err(AddonError::Invalid("invalid hex editor ID"));
        }
        if self.kind == AddonKind::Tables && self.id != TABLES {
            return Err(AddonError::Invalid("invalid tables ID"));
        }
        // The current GitHub Stars package is a regular extension with the same ID.
        if self.kind == AddonKind::GithubStars && self.id != GITHUB_STARS {
            return Err(AddonError::Invalid("invalid GitHub Stars ID"));
        }
        Ok(())
    }

    fn validate_contributions(&self) -> Result<(), AddonError> {
        if self.kind == AddonKind::Extension {
            self.validate_extension_fields()?;
            self.validate_views()?;
            self.validate_editors()?;
            crate::language_tools::validate_all(&self.language_tools)
                .map_err(|(name, reason)| field(name, reason))?;
            super::command_menus::validate(&self.commands)?;
            if !crate::environment::valid_list(&self.environment) {
                return Err(AddonError::Invalid("invalid environment variable list"));
            }
            super::settings::validate(&self.settings, self.credential_help.is_some())?;
        } else if !self.environment.is_empty()
            || !self.editors.is_empty()
            || !self.language_tools.is_empty()
            || !self.settings.is_empty()
        {
            return Err(AddonError::Invalid(
                "environment, editors, language tools and settings require kind extension",
            ));
        } else if !self.views.is_empty() || !self.events.is_empty() {
            return Err(AddonError::Invalid("views require kind extension"));
        } else if self.document_search.is_some()
            || self.credential_help.is_some()
            || self.document_icon.is_some()
            || self.commands.iter().any(|command| {
                command.access.is_some()
                    || command.status_label.is_some()
                    || super::command_menus::declares_placement(command)
            })
        {
            return Err(AddonError::Invalid("contributions require kind extension"));
        }
        Ok(())
    }

    /// Field checks of a `kind = "extension"` manifest, each naming the field.
    fn validate_extension_fields(&self) -> Result<(), AddonError> {
        let invalid_text = |text: &str, max| {
            text.trim().is_empty() || text.len() > max || text.chars().any(char::is_control)
        };
        if self.id == COLOR_PICKER {
            return Err(field("id", format!("`{COLOR_PICKER}` is reserved")));
        }
        check_platform(self.platform.as_deref())?;
        if self.editor_access != EditorAccess::None {
            return Err(field(
                "editor_access",
                "leave it unset and set `access` per command",
            ));
        }
        if self.commands.is_empty()
            && self.document_search.is_none()
            && self.views.is_empty()
            && self.editors.is_empty()
            && self.language_tools.is_empty()
        {
            return Err(field(
                "commands",
                "declare at least one command, view, editor, language tool, or document_search",
            ));
        }
        if self
            .document_search
            .as_deref()
            .is_some_and(|text| invalid_text(text, 100))
        {
            return Err(field(
                "document_search",
                "use a single line of at most 100 bytes",
            ));
        }
        if self.document_search.is_none() {
            if self.credential_help.is_some() {
                return Err(field("credential_help", "requires document_search"));
            }
            if self.document_icon.is_some() {
                return Err(field("document_icon", "requires document_search"));
            }
        }
        if self
            .credential_help
            .as_deref()
            .is_some_and(|text| invalid_text(text, MAX_CREDENTIAL_HELP))
        {
            return Err(field(
                "credential_help",
                format!("use a single line of at most {MAX_CREDENTIAL_HELP} bytes"),
            ));
        }
        let max_label = creso_extension_api::extension::MAX_LABEL;
        if let Some(index) = self.commands.iter().position(|command| {
            command
                .status_label
                .as_deref()
                .is_some_and(|text| invalid_text(text, max_label))
        }) {
            return Err(field(
                format!("commands[{index}].status_label"),
                format!("use a single line of at most {max_label} bytes"),
            ));
        }
        Ok(())
    }

    fn validate_views(&self) -> Result<(), AddonError> {
        let mut ids = HashSet::new();
        let mut topics = HashSet::new();
        if self.views.len() > creso_extension_api::ui::MAX_VIEWS
            || (self.views.is_empty() && !self.events.is_empty())
            || !self.events.iter().all(|topic| topics.insert(*topic))
            || !self.views.iter().all(|view| ids.insert(&view.id))
        {
            return Err(AddonError::Invalid("invalid views"));
        }
        if let Some(error) = self.views.iter().find_map(|view| view.validate().err()) {
            tracing::debug!(%error, "rejected view contribution");
            return Err(AddonError::Invalid("invalid view id, title or condition"));
        }
        Ok(())
    }

    fn validate_editors(&self) -> Result<(), AddonError> {
        let mut ids = HashSet::new();
        if self.editors.len() > 16 || !self.editors.iter().all(|editor| ids.insert(&editor.id)) {
            return Err(AddonError::Invalid("invalid editors"));
        }
        if let Some(error) = self
            .editors
            .iter()
            .find_map(|editor| editor.validate().err())
        {
            tracing::debug!(%error, "rejected editor contribution");
            return Err(AddonError::Invalid(
                "invalid editor id, title or file extensions",
            ));
        }
        Ok(())
    }

    /// Checks the package id, name, description, and command ids and labels.
    fn validate_metadata(&self) -> Result<(), AddonError> {
        if !valid_id(&self.id) {
            return Err(field(
                "id",
                format!(
                    "`{}` is not a publisher-qualified id such as `your-name.tool` (lowercase letters, digits, and hyphens)",
                    shorten(&self.id)
                ),
            ));
        }
        if self.name.trim().is_empty() || self.name.len() > 100 {
            return Err(field("name", "use 1 to 100 bytes"));
        }
        if self.description.len() > 500 {
            return Err(field("description", "use at most 500 bytes"));
        }
        if self.commands.len() > 32 {
            return Err(field("commands", "declare at most 32 commands"));
        }
        let mut command_ids = HashSet::new();
        for (index, command) in self.commands.iter().enumerate() {
            if !valid_segment(&command.id) {
                return Err(field(
                    format!("commands[{index}].id"),
                    format!(
                        "`{}` must use lowercase letters, digits, and hyphens",
                        shorten(&command.id)
                    ),
                ));
            }
            if !command_ids.insert(&command.id) {
                return Err(field(
                    format!("commands[{index}].id"),
                    format!("`{}` is used twice", command.id),
                ));
            }
            if command.label.trim().is_empty() || command.label.len() > 100 {
                return Err(field(
                    format!("commands[{index}].label"),
                    "use 1 to 100 bytes",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn validate(&self) -> Result<(), AddonError> {
        self.validate_metadata()?;
        self.validate_reserved_ids()?;
        self.validate_contributions()?;
        if self.kind != AddonKind::ImageTool && !self.image_formats.is_empty() {
            return Err(AddonError::Invalid("image formats require an image tool"));
        }
        self.validate_document_formats()?;
        self.validate_image_modes()?;
        match self.kind {
            AddonKind::ImageTool
                if self
                    .platform
                    .as_ref()
                    .is_none_or(|platform| !valid_platform(platform))
                    || self.commands.is_empty()
                    || self.image_formats.is_empty()
                    || has_duplicates(&self.image_formats)
                    || self.editor_access != EditorAccess::None =>
            {
                Err(AddonError::Invalid("invalid image tool"))
            }
            AddonKind::DocumentProvider
                if self
                    .platform
                    .as_ref()
                    .is_none_or(|platform| !valid_platform(platform))
                    || !self.commands.is_empty()
                    || self.editor_access != EditorAccess::None =>
            {
                Err(AddonError::Invalid("invalid document provider"))
            }
            AddonKind::Language
                if self
                    .id
                    .strip_prefix(LANGUAGE_PREFIX)
                    .is_none_or(|id| !valid_segment(id))
                    || self.platform.is_some()
                    || !self.commands.is_empty()
                    || self.editor_access != EditorAccess::None =>
            {
                Err(AddonError::Invalid("invalid language extension"))
            }
            AddonKind::HexEditor | AddonKind::Tables | AddonKind::GithubStars
                if self.platform.is_some()
                    || !self.commands.is_empty()
                    || self.editor_access != EditorAccess::None =>
            {
                Err(AddonError::Invalid(match self.kind {
                    AddonKind::HexEditor => "invalid hex editor extension",
                    AddonKind::Tables => "invalid tables extension",
                    _ => "invalid GitHub Stars extension",
                }))
            }
            AddonKind::Editor
                if self.id == COLOR_PICKER
                    || self.commands.is_empty()
                    || self.platform.is_some() =>
            {
                Err(AddonError::Invalid("invalid editor add-on"))
            }
            AddonKind::ColorPicker
                if self.id != COLOR_PICKER
                    || (self.api_version >= color_api::VERSION
                        && self
                            .platform
                            .as_ref()
                            .is_none_or(|platform| !valid_platform(platform)))
                    || self.commands.len() != 1
                    || self
                        .commands
                        .first()
                        .is_none_or(|command| command.id != EDIT_COLOR)
                    || self.editor_access != EditorAccess::None =>
            {
                Err(AddonError::Invalid("invalid color provider"))
            }
            _ => Ok(()),
        }
    }
}

/// Parses a development folder's manifest for this machine: packages get `platform` from the
/// packager, a folder always runs here.
///
/// # Errors
/// Fails when the TOML does not decode into a manifest.
pub(super) fn host_platform_manifest(text: &str) -> Result<AddonManifest, AddonError> {
    let mut manifest: AddonManifest = toml::from_str(text)?;
    manifest.platform = Some(host_platform());
    Ok(manifest)
}

pub(super) fn field(field: impl Into<String>, reason: impl Into<String>) -> AddonError {
    AddonError::Field {
        field: field.into(),
        reason: reason.into(),
    }
}

/// `text` cut to 64 characters for an error message.
fn shorten(text: &str) -> String {
    let mut out: String = text.chars().take(64).collect();
    if out.len() < text.len() {
        out.push('…');
    }
    out
}

/// A native package's `platform`: `<os>-<arch>` such as `linux-x86_64`.
pub(super) fn check_platform(platform: Option<&str>) -> Result<(), AddonError> {
    match platform {
        None => Err(field(
            "platform",
            format!("missing (for example \"{}\")", host_platform()),
        )),
        Some(platform) if !valid_platform(platform) => Err(field(
            "platform",
            format!(
                "`{}` is not `<os>-<arch>` such as `linux-x86_64`",
                shorten(platform)
            ),
        )),
        Some(_) => Ok(()),
    }
}

fn has_duplicates<T: PartialEq>(items: &[T]) -> bool {
    items
        .iter()
        .enumerate()
        .any(|(index, item)| items.iter().take(index).any(|previous| previous == item))
}
