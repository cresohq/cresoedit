//! Filename and language associations shared by embedded and user icon packs.

use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FolderIconStyle {
    #[default]
    Uniform,
    Semantic,
}

type Associations = BTreeMap<String, String>;

fn associations<'de, D: Deserializer<'de>>(de: D) -> Result<Associations, D::Error> {
    Ok(Associations::deserialize(de)?
        .into_iter()
        .map(|(key, path)| (key.to_ascii_lowercase(), path))
        .collect())
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct IconAssociations {
    #[serde(deserialize_with = "associations")]
    pub file_names: Associations,
    #[serde(deserialize_with = "associations")]
    pub file_extensions: Associations,
    #[serde(deserialize_with = "associations")]
    pub language_ids: Associations,
    #[serde(deserialize_with = "associations")]
    pub folder_names: Associations,
    #[serde(deserialize_with = "associations")]
    pub folder_names_open: Associations,
}

impl IconAssociations {
    fn paths(&self) -> impl Iterator<Item = &str> {
        [
            &self.file_names,
            &self.file_extensions,
            &self.language_ids,
            &self.folder_names,
            &self.folder_names_open,
        ]
        .into_iter()
        .flat_map(|table| table.values().map(String::as_str))
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct IconPackManifest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    pub default_file: String,
    pub default_folder: String,
    pub default_folder_open: String,
    #[serde(flatten)]
    pub(crate) icons: IconAssociations,
    #[serde(default)]
    pub(crate) light: IconAssociations,
}

impl IconPackManifest {
    pub fn asset_paths(&self) -> impl Iterator<Item = &str> {
        [
            self.default_file.as_str(),
            &self.default_folder,
            &self.default_folder_open,
        ]
        .into_iter()
        .chain(self.icons.paths())
        .chain(self.light.paths())
    }

    fn lookup(
        &self,
        key: &str,
        light: bool,
        table: fn(&IconAssociations) -> &Associations,
    ) -> Option<&str> {
        light
            .then(|| table(&self.light).get(key))
            .flatten()
            .or_else(|| table(&self.icons).get(key))
            .map(String::as_str)
    }

    pub fn resolve_file_specific(&self, name: &str, language: &str, light: bool) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.lookup(&name, light, |a| &a.file_names)
            .or_else(|| {
                name.match_indices('.').find_map(|(offset, _)| {
                    self.lookup(name.get(offset + 1..)?, light, |a| &a.file_extensions)
                })
            })
            .or_else(|| self.lookup(&language.to_ascii_lowercase(), light, |a| &a.language_ids))
    }

    pub fn resolve_file(&self, name: &str, language: &str, light: bool) -> &str {
        self.resolve_file_specific(name, language, light)
            .unwrap_or(&self.default_file)
    }

    pub fn resolve_folder(
        &self,
        name: &str,
        open: bool,
        style: FolderIconStyle,
        light: bool,
    ) -> &str {
        if style == FolderIconStyle::Semantic {
            let table: fn(&IconAssociations) -> &Associations = if open {
                |a| &a.folder_names_open
            } else {
                |a| &a.folder_names
            };
            if let Some(path) = self.lookup(&name.to_ascii_lowercase(), light, table) {
                return path;
            }
        }
        if open {
            &self.default_folder_open
        } else {
            &self.default_folder
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolves_by_specificity_then_appearance() -> Result<(), serde_json::Error> {
        let pack: IconPackManifest = serde_json::from_str(
            r#"{
            "id":"test","name":"Test","default_file":"file","default_folder":"closed","default_folder_open":"open",
            "file_names":{"Name.D.TS":"named"}, "file_extensions":{"D.TS":"definition","ts":"ts"},
            "language_ids":{"rust":"rs"},"light":{"file_extensions":{"ts":"light-ts"}},
            "folder_names":{"src":"source",".git":"git"},"folder_names_open":{"src":"source-open"}
        }"#,
        )?;
        assert_eq!(pack.resolve_file("NAME.d.ts", "", true), "named");
        assert_eq!(pack.resolve_file("index.D.ts", "", true), "definition");
        assert_eq!(pack.resolve_file("app.TS", "rust", true), "light-ts");
        assert_eq!(pack.resolve_file("", "rust", false), "rs");
        assert_eq!(pack.resolve_file("unknown", "", true), "file");
        assert_eq!(pack.resolve_file_specific("unknown", "", true), None);
        assert_eq!(
            pack.resolve_file_specific("app.TS", "rust", true),
            Some("light-ts")
        );
        for name in ["src", ".git"] {
            assert_eq!(
                pack.resolve_folder(name, false, FolderIconStyle::Uniform, false),
                "closed"
            );
            assert_eq!(
                pack.resolve_folder(name, true, FolderIconStyle::Uniform, false),
                "open"
            );
        }
        assert_eq!(
            pack.resolve_folder("SRC", true, FolderIconStyle::Semantic, false),
            "source-open"
        );
        assert_eq!(
            pack.resolve_folder("src", false, FolderIconStyle::Semantic, false),
            "source"
        );
        assert_eq!(
            pack.resolve_folder(".git", true, FolderIconStyle::Semantic, false),
            "open"
        );
        Ok(())
    }
}
