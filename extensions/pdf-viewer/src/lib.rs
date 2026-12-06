//! PDF Viewer extension: serves the paged-document protocol (`creso_extension_api::paged`)
//! with a statically linked PDFium.
//!
//! Only macOS has a pinned PDFium build so far. On other platforms the crate still compiles, so
//! the workspace builds there, but [`serve`] answers every request with an error.

#[cfg(target_os = "macos")]
mod coords;
#[cfg(target_os = "macos")]
mod document;
#[cfg(target_os = "macos")]
mod save;
#[cfg(all(test, target_os = "macos"))]
mod tests;
#[cfg(target_os = "macos")]
mod text;

use std::io::{self, BufRead, Write};

use creso_extension_api::paged::{PagedRequest, PagedResponse};
#[cfg(target_os = "macos")]
use pdfium_render::prelude::Pdfium;

#[cfg(target_os = "macos")]
pub use document::Session;

/// Reads requests line by line, answers each one, and returns on `close` or end of input.
///
/// # Errors
/// Fails only when writing a response fails.
#[cfg(target_os = "macos")]
pub fn serve(input: impl BufRead, output: impl Write) -> io::Result<()> {
    let pdfium = Pdfium::bind_to_statically_linked_library().map(Pdfium::new);
    serve_with(pdfium.as_ref().ok(), input, output)
}

/// Reads requests line by line and answers each one with an error, because this platform has no
/// PDFium build yet. Returns on `close` or end of input.
///
/// # Errors
/// Fails only when writing a response fails.
#[cfg(not(target_os = "macos"))]
pub fn serve(input: impl BufRead, output: impl Write) -> io::Result<()> {
    answer_requests(input, output, |request| PagedResponse::Error {
        id: request.id(),
        message: "The PDF Viewer is not available on this platform yet".into(),
    })
}

/// [`serve`] with an already bound PDFium (`None` answers every request with an error).
///
/// # Errors
/// Fails only when writing a response fails.
#[cfg(target_os = "macos")]
pub fn serve_with(
    pdfium: Option<&Pdfium>,
    input: impl BufRead,
    output: impl Write,
) -> io::Result<()> {
    let mut session = pdfium.map(Session::new);
    answer_requests(input, output, |request| match session.as_mut() {
        Some(session) => session.handle(request),
        None => PagedResponse::Error {
            id: request.id(),
            message: "PDFium could not be loaded".into(),
        },
    })
}

/// The protocol loop: one JSON request per line, one JSON response per line, until `close` or
/// end of input. Blank lines are skipped and unreadable requests get an error with id `0`.
fn answer_requests(
    input: impl BufRead,
    mut output: impl Write,
    mut answer: impl FnMut(PagedRequest) -> PagedResponse,
) -> io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<PagedRequest>(&line) {
            Ok(PagedRequest::Close { .. }) => return Ok(()),
            Ok(request) => answer(request),
            Err(error) => PagedResponse::Error {
                id: 0,
                message: format!("Invalid request: {error}"),
            },
        };
        serde_json::to_writer(&mut output, &response)?;
        output.write_all(b"\n")?;
        output.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod protocol_tests {
    use std::error::Error;

    use creso_extension_api::paged::{PagedRequest, PagedResponse};

    use super::answer_requests;

    fn run(input: &str) -> Result<Vec<PagedResponse>, Box<dyn Error>> {
        let mut output = Vec::new();
        answer_requests(input.as_bytes(), &mut output, |request| {
            PagedResponse::Error {
                id: request.id(),
                message: "unavailable".into(),
            }
        })?;
        String::from_utf8(output)?
            .lines()
            .map(|line| serde_json::from_str(line).map_err(Into::into))
            .collect()
    }

    #[test]
    fn answers_each_request_and_stops_on_close() -> Result<(), Box<dyn Error>> {
        let open = serde_json::to_string(&PagedRequest::Open {
            id: 7,
            source: "a.pdf".into(),
        })?;
        let close = serde_json::to_string(&PagedRequest::Close { id: 8 })?;
        let responses = run(&format!("{open}\n\n   \nnot json\n{close}\n{open}\n"))?;
        let ids: Vec<u64> = responses.iter().map(PagedResponse::id).collect();
        assert_eq!(ids, [7, 0]);
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn serve_reports_the_missing_platform_support() -> Result<(), Box<dyn Error>> {
        let open = serde_json::to_string(&PagedRequest::Open {
            id: 3,
            source: "a.pdf".into(),
        })?;
        let mut output = Vec::new();
        super::serve(format!("{open}\n").as_bytes(), &mut output)?;
        let response: PagedResponse = serde_json::from_str(String::from_utf8(output)?.trim())?;
        assert!(matches!(
            response,
            PagedResponse::Error { id: 3, ref message } if message.contains("not available")
        ));
        Ok(())
    }
}
