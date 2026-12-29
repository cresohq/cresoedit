use std::time::Duration;

use creso_extension_api::protocol::{Item, ItemKind, Response};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use sha2::{Digest, Sha256};
use thiserror::Error;
use ureq::{Agent, Body};

use crate::paging::{FOLDERS_PER_PAGE, PagePlan, plan_page};

mod manage;

const NOTE_FIELDS: &str = "title,body,markup_language,deleted_time,encryption_applied,is_locked";

#[derive(Debug, Error)]
pub(crate) enum JoplinError {
    #[error("Enter the authorization token from Joplin's Web Clipper settings")]
    MissingToken,
    #[error("Joplin is unavailable. Open Joplin Desktop and enable the Web Clipper service.")]
    Disconnected,
    #[error("Joplin rejected the authorization token. Check the Web Clipper settings.")]
    Unauthorized,
    #[error("Joplin could not find this item")]
    NotFound,
    #[error("Joplin returned HTTP {0}")]
    Http(u16),
    #[error("Could not read the response from Joplin")]
    InvalidResponse,
    #[error(
        "This note changed in Joplin. Keep your edits, then reopen the latest note before saving."
    )]
    Conflict,
    #[error("Unlock this note in Joplin before opening or saving it")]
    Locked,
    #[error("This note is encrypted. Open Joplin and let it finish decrypting the note.")]
    Encrypted,
    #[error("This sidebar action needs a newer version of the Joplin extension")]
    UnsupportedAction,
    #[error("Enter a single-line title of at most 1024 bytes")]
    InvalidTitle,
    #[error("This item changed in Joplin. Refresh the sidebar and try again.")]
    Changed,
    #[error("Move the notes and sub-notebooks out of this notebook before trashing it.")]
    NotEmpty,
}

pub(crate) struct Joplin {
    agent: Agent,
    base: String,
    token: String,
}

#[derive(Deserialize)]
struct Page<T> {
    items: Vec<T>,
    #[serde(default)]
    has_more: bool,
}

#[derive(Deserialize)]
struct Summary {
    id: String,
    title: String,
}

#[derive(Deserialize)]
struct Folder {
    #[serde(flatten)]
    summary: Summary,
    #[serde(default)]
    children: Vec<Self>,
}

#[derive(Deserialize)]
struct Note {
    title: String,
    body: String,
    markup_language: u8,
    #[serde(default)]
    deleted_time: u64,
    #[serde(default)]
    encryption_applied: u8,
    #[serde(default)]
    is_locked: u8,
}

impl Note {
    fn revision(&self) -> String {
        format!("{}:{:x}", self.markup_language, Sha256::digest(&self.body))
    }

    const fn validate(&self) -> Result<(), JoplinError> {
        if self.deleted_time != 0 {
            return Err(JoplinError::NotFound);
        }
        if self.is_locked != 0 {
            return Err(JoplinError::Locked);
        }
        if self.encryption_applied != 0 {
            return Err(JoplinError::Encrypted);
        }
        Ok(())
    }

    fn into_document(self) -> Response {
        let revision = self.revision();
        let language = if self.markup_language == 2 {
            "html"
        } else {
            "md"
        };
        Response::Document {
            title: label(&self.title),
            language: language.into(),
            text: self.body,
            revision,
        }
    }
}

impl Joplin {
    pub(crate) fn connect(token: String) -> Result<Self, JoplinError> {
        if token.trim().is_empty() {
            return Err(JoplinError::MissingToken);
        }
        let discovery = agent(Duration::from_millis(500));
        let base = (41184..=41194)
            .map(|port| format!("http://127.0.0.1:{port}"))
            .find(|base| {
                discovery
                    .get(format!("{base}/ping"))
                    .call()
                    .and_then(|mut response| response.body_mut().read_to_string())
                    .is_ok_and(|body| body == "JoplinClipperServer")
            })
            .ok_or(JoplinError::Disconnected)?;
        Ok(Self {
            agent: agent(Duration::from_secs(5)),
            base,
            token,
        })
    }

    pub(crate) fn list(
        &self,
        parent: Option<&str>,
        query: &str,
        page: u32,
    ) -> Result<Response, JoplinError> {
        let page_number = page.to_string();
        let paging = [
            ("fields", "id,title"),
            ("limit", "50"),
            ("page", &page_number),
        ];
        if !query.is_empty() {
            let notes: Page<Summary> =
                self.get("search", paging.into_iter().chain([("query", query)]))?;
            return Ok(Response::List {
                items: notes.items.into_iter().map(document_item).collect(),
                has_more: notes.has_more,
            });
        }

        let folders = self.folders(parent)?;
        match plan_page(folders.len(), page) {
            PagePlan::Folders { skip, more } => Ok(Response::List {
                has_more: more || parent.is_some(),
                items: folders
                    .into_iter()
                    .skip(skip)
                    .take(FOLDERS_PER_PAGE)
                    .collect(),
            }),
            PagePlan::Notes(note_page) => {
                let Some(id) = parent else {
                    return Ok(Response::List {
                        items: Vec::new(),
                        has_more: false,
                    });
                };
                let id = item_id(id)?;
                let note_page = note_page.to_string();
                let paging = [
                    ("fields", "id,title"),
                    ("limit", "50"),
                    ("page", note_page.as_str()),
                ];
                let notes: Page<Summary> = self.get(&format!("folders/{id}/notes"), paging)?;
                Ok(Response::List {
                    items: notes.items.into_iter().map(document_item).collect(),
                    has_more: notes.has_more,
                })
            }
        }
    }

    pub(crate) fn open(&self, id: &str) -> Result<Response, JoplinError> {
        Ok(self.note(id)?.into_document())
    }

    fn folders(&self, parent: Option<&str>) -> Result<Vec<Item>, JoplinError> {
        let folders: Vec<Folder> = self.get(
            "folders",
            [("as_tree", "1"), ("fields", "id,title,parent_id")],
        )?;
        folder_items(folders, parent).ok_or(JoplinError::NotFound)
    }

    pub(crate) fn save(
        &self,
        id: &str,
        revision: &str,
        text: &str,
    ) -> Result<Response, JoplinError> {
        let current = self.note(id)?;
        if current.body == text
            && revision
                .split_once(':')
                .is_some_and(|(markup, _)| markup == current.markup_language.to_string())
        {
            return Ok(Response::Saved {
                revision: current.revision(),
            });
        }
        if current.revision() != revision {
            return Err(JoplinError::Conflict);
        }
        let mut response = self
            .agent
            .put(format!("{}/notes/{id}", self.base))
            .query("token", &self.token)
            .content_type("application/json")
            .send(json!({ "body": text }).to_string())
            .map_err(|error| map_http_error(&error))?;
        let note: Note = read_json(response.body_mut())?;
        if note.body != text || note.markup_language != current.markup_language {
            return Err(JoplinError::InvalidResponse);
        }
        Ok(Response::Saved {
            revision: note.revision(),
        })
    }

    fn note(&self, id: &str) -> Result<Note, JoplinError> {
        let id = item_id(id)?;
        let note: Note = self.get(&format!("notes/{id}"), [("fields", NOTE_FIELDS)])?;
        note.validate()?;
        Ok(note)
    }

    fn get<'a, T: DeserializeOwned>(
        &self,
        endpoint: &str,
        query: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<T, JoplinError> {
        let mut response = self
            .agent
            .get(format!("{}/{endpoint}", self.base))
            .query("token", &self.token)
            .query_pairs(query)
            .call()
            .map_err(|error| map_http_error(&error))?;
        read_json(response.body_mut())
    }
}

fn read_json<T: DeserializeOwned>(body: &mut Body) -> Result<T, JoplinError> {
    let bytes = body
        .read_to_vec()
        .map_err(|_| JoplinError::InvalidResponse)?;
    serde_json::from_slice(&bytes).map_err(|_| JoplinError::InvalidResponse)
}

fn agent(timeout: Duration) -> Agent {
    Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(timeout))
        .build()
        .into()
}

const fn map_http_error(error: &ureq::Error) -> JoplinError {
    match error {
        ureq::Error::StatusCode(401 | 403) => JoplinError::Unauthorized,
        ureq::Error::StatusCode(404) => JoplinError::NotFound,
        ureq::Error::StatusCode(code) => JoplinError::Http(*code),
        _ => JoplinError::Disconnected,
    }
}

fn item_id(id: &str) -> Result<&str, JoplinError> {
    if id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(id)
    } else {
        Err(JoplinError::NotFound)
    }
}

fn folder_items(folders: Vec<Folder>, parent: Option<&str>) -> Option<Vec<Item>> {
    let children = match parent {
        None => folders,
        Some(id) => find_children(folders, id)?,
    };
    Some(
        children
            .into_iter()
            .map(|folder| {
                Item::new(
                    folder.summary.id,
                    label(&folder.summary.title),
                    ItemKind::Folder,
                )
            })
            .collect(),
    )
}

fn find_children(folders: Vec<Folder>, id: &str) -> Option<Vec<Folder>> {
    folders.into_iter().find_map(|folder| {
        if folder.summary.id == id {
            Some(folder.children)
        } else {
            find_children(folder.children, id)
        }
    })
}

fn document_item(note: Summary) -> Item {
    Item::new(note.id, label(&note.title), ItemKind::Document)
}

/// Longest label CresoEdit accepts, in UTF-8 bytes.
const MAX_LABEL: usize = 1024;

/// A sidebar label for `title`: one line, at most [`MAX_LABEL`] bytes, never empty.
fn label(title: &str) -> String {
    let single_line: String = title
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let mut label = String::new();
    for ch in single_line.trim().chars() {
        if label.len() + ch.len_utf8() > MAX_LABEL {
            break;
        }
        label.push(ch);
    }
    if label.trim().is_empty() {
        "Untitled".into()
    } else {
        label
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_nested_notebooks_and_distinguishes_empty_from_unknown()
    -> Result<(), Box<dyn std::error::Error>> {
        let json = r#"[{"id":"parent","title":"Work","children":[
            {"id":"child","title":"Projects","children":[{"id":"leaf","title":" "}]}
        ]}]"#;
        let roots = folder_items(serde_json::from_str(json)?, None).ok_or("missing roots")?;
        assert!(
            matches!(roots.as_slice(), [Item { id, label, kind: ItemKind::Folder, .. }]
            if id == "parent" && label == "Work")
        );
        let leaves =
            folder_items(serde_json::from_str(json)?, Some("child")).ok_or("missing child")?;
        assert!(
            matches!(leaves.as_slice(), [Item { id, label, kind: ItemKind::Folder, .. }]
            if id == "leaf" && label == "Untitled")
        );
        assert!(
            folder_items(serde_json::from_str(json)?, Some("leaf"))
                .is_some_and(|items| items.is_empty())
        );
        assert!(folder_items(serde_json::from_str(json)?, Some("missing")).is_none());
        Ok(())
    }

    #[test]
    fn parses_note_pages_and_maps_documents() -> Result<(), serde_json::Error> {
        let page: Page<Summary> =
            serde_json::from_str(r#"{"items":[{"id":"note","title":"Café"}],"has_more":true}"#)?;
        assert!(page.has_more);
        let items: Vec<_> = page.items.into_iter().map(document_item).collect();
        assert!(
            matches!(items.as_slice(), [Item { id, label, kind: ItemKind::Document, .. }]
            if id == "note" && label == "Café")
        );

        let empty: Page<Summary> = serde_json::from_str(r#"{"items":[]}"#)?;
        assert!(!empty.has_more);
        assert!(empty.items.is_empty());
        Ok(())
    }

    #[test]
    fn maps_note_markup_and_generates_revision_from_markup_and_body()
    -> Result<(), Box<dyn std::error::Error>> {
        const BODY_HASH: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        for (markup, expected_language) in [(1, "md"), (2, "html")] {
            let note: Note = serde_json::from_value(json!({
                "title": "",
                "body": "abc",
                "markup_language": markup,
            }))?;
            note.validate()?;
            assert!(matches!(
                note.into_document(),
                Response::Document { title, language, text, revision }
                    if title == "Untitled" && language == expected_language && text == "abc"
                        && revision == format!("{markup}:{BODY_HASH}")
            ));
        }
        Ok(())
    }

    #[test]
    fn flags_unavailable_notes_from_json() -> Result<(), serde_json::Error> {
        for (field, expected) in [
            ("deleted_time", JoplinError::NotFound),
            ("is_locked", JoplinError::Locked),
            ("encryption_applied", JoplinError::Encrypted),
        ] {
            let note: Note = serde_json::from_str(&format!(
                r#"{{"title":"Note","body":"abc","markup_language":1,"{field}":1}}"#
            ))?;
            assert_eq!(
                note.validate()
                    .err()
                    .map(|err| std::mem::discriminant(&err)),
                Some(std::mem::discriminant(&expected))
            );
        }
        Ok(())
    }

    #[test]
    fn labels_are_single_bounded_lines() {
        assert_eq!(label("a\tb\nc"), "a b c");
        assert_eq!(label(" \n "), "Untitled");
        let long = label(&"é".repeat(600));
        assert!(long.len() <= MAX_LABEL && long.chars().all(|ch| ch == 'é'));
    }
}
