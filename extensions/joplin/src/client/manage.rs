//! Write only the properties the user changed. In particular a move never sends a note body.
use creso_extension_api::protocol::{Item, ItemKind, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Joplin, JoplinError, Page, Summary, item_id, label, map_http_error, read_json};

#[derive(Deserialize)]
struct Metadata {
    title: String,
    // Required so we fail closed on servers without trash support.
    deleted_time: u64,
    encryption_applied: u8,
    #[serde(default)]
    is_locked: u8,
}

const fn collection(kind: ItemKind) -> Result<&'static str, JoplinError> {
    match kind {
        ItemKind::Document => Ok("notes"),
        ItemKind::Folder => Ok("folders"),
        _ => Err(JoplinError::UnsupportedAction),
    }
}

fn title_field(title: &str) -> Result<&str, JoplinError> {
    if title.is_empty() || title != label(title) {
        return Err(JoplinError::InvalidTitle);
    }
    Ok(title)
}

impl Joplin {
    fn metadata(&self, endpoint: &str, kind: ItemKind) -> Result<Metadata, JoplinError> {
        let fields = if kind == ItemKind::Document {
            "title,deleted_time,encryption_applied,is_locked"
        } else {
            "title,deleted_time,encryption_applied"
        };
        let current: Metadata = self.get(endpoint, [("fields", fields)])?;
        if current.deleted_time != 0 {
            return Err(JoplinError::NotFound);
        }
        if current.encryption_applied != 0 {
            return Err(JoplinError::Encrypted);
        }
        if current.is_locked != 0 {
            return Err(JoplinError::Locked);
        }
        Ok(current)
    }

    fn destination(&self, id: &str) -> Result<(), JoplinError> {
        self.metadata(&format!("folders/{}", item_id(id)?), ItemKind::Folder)?;
        Ok(())
    }

    fn checked_endpoint(&self, item: &Item) -> Result<String, JoplinError> {
        let endpoint = format!("{}/{}", collection(item.kind)?, item_id(&item.id)?);
        if label(&self.metadata(&endpoint, item.kind)?.title) != item.label {
            return Err(JoplinError::Changed);
        }
        Ok(endpoint)
    }

    pub(crate) fn create(
        &self,
        parent: Option<&str>,
        kind: ItemKind,
        title: &str,
    ) -> Result<Response, JoplinError> {
        let title = title_field(title)?;
        let endpoint = collection(kind)?;
        let data = if let Some(parent) = parent {
            self.destination(parent)?;
            if kind == ItemKind::Document {
                json!({"title": title, "parent_id": parent, "body": ""})
            } else {
                json!({"title": title, "parent_id": parent})
            }
        } else if kind == ItemKind::Document {
            return Err(JoplinError::NotFound);
        } else {
            json!({"title": title})
        };
        let mut response = self
            .agent
            .post(format!("{}/{endpoint}", self.base))
            .query("token", &self.token)
            .content_type("application/json")
            .send(data.to_string())
            .map_err(|error| map_http_error(&error))?;
        let created: Summary = read_json(response.body_mut())?;
        item_id(&created.id).map_err(|_| JoplinError::InvalidResponse)?;
        Ok(Response::Created {
            item: Item::new(created.id, label(&created.title), kind),
        })
    }

    fn update(&self, item: &Item, field: &str, value: &str) -> Result<Response, JoplinError> {
        let endpoint = self.checked_endpoint(item)?;
        let mut response = self
            .agent
            .put(format!("{}/{endpoint}", self.base))
            .query("token", &self.token)
            .content_type("application/json")
            .send(json!({(field): value}).to_string())
            .map_err(|error| map_http_error(&error))?;
        let updated: Value = read_json(response.body_mut())?;
        if updated.get("id").and_then(Value::as_str) != Some(&item.id)
            || updated.get(field).and_then(Value::as_str) != Some(value)
        {
            return Err(JoplinError::InvalidResponse);
        }
        Ok(Response::Changed)
    }

    pub(crate) fn rename(&self, item: &Item, title: &str) -> Result<Response, JoplinError> {
        self.update(item, "title", title_field(title)?)
    }

    pub(crate) fn move_note(&self, item: &Item, parent: &str) -> Result<Response, JoplinError> {
        if item.kind != ItemKind::Document {
            return Err(JoplinError::UnsupportedAction);
        }
        self.destination(parent)?;
        self.update(item, "parent_id", parent)
    }

    pub(crate) fn trash(&self, item: &Item) -> Result<Response, JoplinError> {
        let endpoint = self.checked_endpoint(item)?;
        if item.kind == ItemKind::Folder {
            let notes: Page<Value> = self.get(
                &format!("{endpoint}/notes"),
                [("fields", "id"), ("limit", "1")],
            )?;
            if !notes.items.is_empty()
                || notes.has_more
                || !self.folders(Some(&item.id))?.is_empty()
            {
                return Err(JoplinError::NotEmpty);
            }
        }
        self.agent
            .delete(format!("{}/{endpoint}", self.base))
            .query("token", &self.token)
            .call()
            .map_err(|error| map_http_error(&error))?;
        Ok(Response::Changed)
    }
}

#[cfg(test)]
mod tests;
