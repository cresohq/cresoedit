//! Single-grammar languages added after the editor shipped. Catalog entries advertise a
//! language, but only installed packs participate in file detection and language cycling.
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::{Mutex, OnceLock, PoisonError, RwLock};

use super::{ADDONS, AddonError, AddonSpec, File, Manifest, Path, ZipArchive, io, read_manifest};
use crate::LanguageId;
use crate::bracket_depth::rules::{Rules, pack_rules};

/// Shared by the signed release entry and the ZIP's manifest.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanguageDefinition {
    /// Human-readable name in the language picker.
    pub name: String,
    /// Lowercase suffixes without a leading dot.
    pub extensions: Vec<String>,
    /// Optional token inserted by Toggle Line Comment.
    #[serde(default)]
    pub line_comment: Option<String>,
    /// Lexical rules for ignoring strings and comments when matching brackets.
    #[serde(default)]
    pub brackets: Option<BracketStyle>,
    /// The archive supplies a Tree-sitter symbol query.
    #[serde(default)]
    pub symbols: bool,
}

/// Presets for quotes and block comments. The line comment is always the pack's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BracketStyle {
    /// Single and double quotes.
    Simple,
    /// C-style quotes and block comments.
    C,
    /// As in C, plus backtick strings.
    Javascript,
    /// Triple-quoted strings.
    Python,
    /// Raw strings, character literals and nested block comments.
    Rust,
}

/// An immutable, interned language descriptor. No WASM, queries or user files are interned.
#[derive(Debug, PartialEq, Eq)]
pub struct Pack {
    spec: AddonSpec,
    definition: &'static LanguageDefinition,
    pub(crate) rules: Rules,
}

// Hashing a language in hot paths should not traverse all the file extensions.
impl Hash for Pack {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.spec.id.hash(state);
    }
}

static INTERNED: Mutex<Vec<&Pack>> = Mutex::new(Vec::new());
static ACTIVE: OnceLock<RwLock<Registry>> = OnceLock::new();

#[derive(Default)]
struct Registry {
    by_id: BTreeMap<&'static str, &'static Pack>,
    by_extension: BTreeMap<&'static str, &'static Pack>,
}

impl Registry {
    fn rebuild_extensions(&mut self) {
        self.by_extension.clear();
        for &pack in self.by_id.values() {
            for extension in &pack.definition.extensions {
                self.by_extension.entry(extension).or_insert(pack);
            }
        }
    }
}

fn valid_suffix(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 48
        && value.bytes().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_' | b'+')
        })
}

impl LanguageDefinition {
    fn valid(&self) -> bool {
        !self.name.trim().is_empty()
            && self.name.len() <= 80
            && !self.name.chars().any(char::is_control)
            && (1..=16).contains(&self.extensions.len())
            && self.extensions.iter().all(|ext| valid_suffix(ext))
            && self.line_comment.as_deref().is_none_or(|token| {
                (1..=8).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_punctuation())
            })
    }
}

impl Pack {
    /// Resolves an unknown single-grammar pack. Old ZIPs without a description default to
    /// the package ID as their file extension. Built-in slots retain their own definitions.
    ///
    /// # Errors
    /// Invalid or reserved identifiers, unbounded fields and excessive distinct records.
    pub fn describe(
        id: &str,
        language: Option<&LanguageDefinition>,
    ) -> Result<&'static Self, AddonError> {
        if !valid_suffix(id)
            || id.contains(['_', '+'])
            || !id.starts_with(|c: char| c.is_ascii_lowercase())
            || ADDONS.iter().any(|spec| spec.keys.contains(&id))
            || crate::ALL_LANGUAGES
                .iter()
                .any(|lang| lang.syntax_key() == id)
            || LanguageId::builtin_vscode_id(id).is_some()
            || ADDONS
                .iter()
                .flat_map(|spec| spec.keys)
                .any(|key| super::aliases(key).contains(&id))
        {
            return Err(AddonError::Invalid("invalid or reserved language ID"));
        }
        let definition = language.cloned().unwrap_or_else(|| {
            let mut name = id.to_owned();
            if let Some(first) = name.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            LanguageDefinition {
                name,
                extensions: vec![id.to_owned()],
                ..LanguageDefinition::default()
            }
        });
        if !definition.valid() {
            return Err(AddonError::Invalid("invalid language definition"));
        }

        // AddonSpec, the highlighter and the snippet APIs use process-lifetime keys. Intern
        // once per distinct description, capped even across repeated catalog refreshes.
        let mut entries = INTERNED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(pack) = entries
            .iter()
            .find(|pack| pack.spec.id == id && pack.definition == &definition)
        {
            return Ok(*pack);
        }
        if entries.len() >= 512 {
            return Err(AddonError::Invalid("too many language definitions"));
        }
        let id: &'static str = id.to_owned().leak();
        let types = format!(".{}", definition.extensions.join(", ."));
        let definition: &'static _ = Box::leak(Box::new(definition));
        let rules = pack_rules(definition.brackets, definition.line_comment.as_deref());
        let pack = Box::leak(Box::new(Self {
            spec: AddonSpec {
                id,
                name: &definition.name,
                file_types: types.leak(),
                keys: Box::leak(Box::new([id])),
                definition: Some(definition),
            },
            definition,
            rules,
        }));
        entries.push(pack);
        Ok(pack)
    }

    /// The slot displayed in Extensions.
    pub const fn spec(&self) -> &AddonSpec {
        &self.spec
    }

    /// Line comment token declared by the language.
    pub fn line_comment(&'static self) -> Option<&'static str> {
        self.definition.line_comment.as_deref()
    }

    /// Whether this language supplies a symbol query.
    pub const fn has_symbols(&self) -> bool {
        self.definition.symbols
    }

    /// Changing even a highlighting-only pack can hide or reveal another pack's symbols
    /// when the two claim the same extension. The first installed ID wins.
    pub fn affects_symbols(&self) -> bool {
        self.has_symbols()
            || ACTIVE.get().is_some_and(|active| {
                active
                    .read()
                    .unwrap_or_else(PoisonError::into_inner)
                    .by_id
                    .values()
                    .any(|other| {
                        other.has_symbols()
                            && self.spec.id < other.spec.id
                            && self
                                .definition
                                .extensions
                                .iter()
                                .any(|ext| other.matches(ext))
                    })
            })
    }

    /// Enables file detection after the parser factory was registered.
    pub fn activate(&'static self) {
        let mut registry = ACTIVE
            .get_or_init(RwLock::default)
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        registry.by_id.insert(self.spec.id, self);
        registry.rebuild_extensions();
    }

    /// Removes file associations after a successful uninstall.
    pub fn deactivate(id: &str) {
        if let Some(active) = ACTIVE.get() {
            let mut registry = active.write().unwrap_or_else(PoisonError::into_inner);
            registry.by_id.remove(id);
            registry.rebuild_extensions();
        }
    }

    /// Installed language with this syntax key.
    pub fn installed(id: &str) -> Option<&'static Self> {
        ACTIVE
            .get()?
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .by_id
            .get(id)
            .copied()
    }

    /// Installed languages in stable cycling order.
    pub fn all() -> Vec<&'static Self> {
        ACTIVE.get().map_or_else(Vec::new, |active| {
            active
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .by_id
                .values()
                .copied()
                .collect()
        })
    }

    /// Checks the lower-case extension of a file against this pack.
    pub fn matches(&self, extension: &str) -> bool {
        self.definition
            .extensions
            .iter()
            .any(|ext| ext.eq_ignore_ascii_case(extension))
    }

    pub(crate) fn for_extension(extension: &str) -> Option<LanguageId> {
        ACTIVE
            .get()?
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .by_extension
            .get(extension)
            .copied()
            .map(LanguageId::Pack)
    }

    /// Reads only the manifests of additional language ZIPs. Run on a background thread.
    ///
    /// # Errors
    /// Reports an inaccessible language directory. One broken ZIP cannot hide its neighbors.
    pub fn discover(directory: &Path) -> Result<Vec<&'static Self>, AddonError> {
        let entries = match std::fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut packs = Vec::new();
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let path = entry.path();
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if path.extension().is_none_or(|s| s != "zip")
                || ADDONS.iter().any(|spec| spec.id == id)
            {
                continue;
            }
            match Self::read(&path, id) {
                Ok(pack) => packs.push(pack),
                Err(error) => tracing::warn!(?path, %error, "invalid installed language pack"),
            }
        }
        Ok(packs)
    }

    fn read(path: &Path, id: &str) -> Result<&'static Self, AddonError> {
        let file = File::open(path)?;
        if file.metadata()?.len() > super::MAX_ARCHIVE_BYTES as u64 {
            return Err(AddonError::TooLarge);
        }
        let Manifest { language, .. } = read_manifest(&mut ZipArchive::new(file)?, id)?;
        Self::describe(id, language.as_ref())
    }
}
