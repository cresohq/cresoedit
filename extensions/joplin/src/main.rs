//! Browse, edit and organize Joplin Desktop notes from the document sidebar.
//!
//! A regular `kind = "extension"` package. CresoEdit sends the Web Clipper token the user
//! entered (`credential_help` in the manifest) with every document request.

mod client;
mod paging;

use client::{Joplin, JoplinError};
use creso_extension_api::extension::{self, Effect, Event, Secret};
use creso_extension_api::protocol::{Action, Response};

fn main() -> std::io::Result<()> {
    extension::run(handle)
}

fn handle(event: Event) -> Effect {
    match event {
        Event::Documents { action, secret, .. } => Effect::Documents {
            response: documents(action, secret).unwrap_or_else(|error| Response::Error {
                message: error.to_string(),
                needs_credentials: matches!(
                    error,
                    JoplinError::MissingToken | JoplinError::Unauthorized
                ),
            }),
        },
        _ => Effect::Error {
            message: "Joplin has no commands".into(),
        },
    }
}

fn documents(action: Action, secret: Option<Secret>) -> Result<Response, JoplinError> {
    let token = secret.ok_or(JoplinError::MissingToken)?;
    let joplin = Joplin::connect(token.expose().to_owned())?;
    match action {
        Action::List {
            parent,
            query,
            page,
            ..
        } => joplin.list(parent.as_deref(), &query, page),
        Action::Open { id, .. } => joplin.open(&id),
        Action::Save {
            id, revision, text, ..
        } => joplin.save(&id, &revision, &text),
        Action::Create {
            parent,
            kind,
            title,
            ..
        } => joplin.create(parent.as_deref(), kind, &title),
        Action::Rename { item, title, .. } => joplin.rename(&item, &title),
        Action::Move { item, parent, .. } => joplin.move_note(&item, &parent),
        Action::Trash { item, .. } => joplin.trash(&item),
        _ => Err(JoplinError::UnsupportedAction),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list() -> Action {
        Action::list(None, String::new(), 1)
    }

    #[test]
    fn a_missing_or_empty_token_asks_for_credentials() {
        for secret in [None, Some(Secret::new("  ".into()))] {
            let effect = handle(Event::documents(list()).with_secret(secret));
            assert!(matches!(
                effect,
                Effect::Documents {
                    response: Response::Error {
                        needs_credentials: true,
                        ..
                    }
                }
            ));
        }
    }

    #[test]
    fn commands_are_rejected() {
        let effect = handle(Event::command("anything"));
        assert!(matches!(effect, Effect::Error { .. }));
    }
}
