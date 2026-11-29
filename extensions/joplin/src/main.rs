mod client;

use std::io::{self, BufReader};

use client::{Joplin, JoplinError};
use creso_extension_api::protocol::{Action, Request, Response};

fn main() -> Result<(), serde_json::Error> {
    let request: Request = serde_json::from_reader(BufReader::new(io::stdin().lock()))?;
    let response = handle(request).unwrap_or_else(|error| Response::Error {
        message: error.to_string(),
        needs_credentials: matches!(error, JoplinError::MissingToken | JoplinError::Unauthorized),
    });
    serde_json::to_writer(io::stdout().lock(), &response)
}

fn handle(request: Request) -> Result<Response, JoplinError> {
    let token = request.secret.ok_or(JoplinError::MissingToken)?;
    let joplin = Joplin::connect(token)?;
    match request.action {
        Action::List {
            parent,
            query,
            page,
        } => joplin.list(parent.as_deref(), &query, page),
        Action::Open { id } => joplin.open(&id),
        Action::Save { id, revision, text } => joplin.save(&id, &revision, &text),
    }
}
