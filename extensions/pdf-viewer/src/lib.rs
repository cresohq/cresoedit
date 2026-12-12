//! PDF Viewer extension: serves the paged-document protocol (`creso_extension_api::paged`)
//! with PDFium, linked statically on macOS and embedded in the executable on Linux.
//!
//! On platforms without a pinned PDFium build the crate still compiles, so the workspace builds
//! there, but [`serve`] answers every request with an error.

#[cfg(pdfium)]
mod binding;
#[cfg(pdfium)]
mod coords;
#[cfg(pdfium)]
mod document;
#[cfg(pdfium)]
mod save;
#[cfg(all(test, pdfium))]
mod tests;
#[cfg(pdfium)]
mod text;

use std::io::{self, BufRead, Write};

use creso_extension_api::paged::{PagedRequest, PagedResponse};
#[cfg(pdfium)]
use pdfium_render::prelude::Pdfium;

#[cfg(pdfium)]
pub use document::Session;

/// Reads requests line by line, answers each one, and returns on `close` or end of input.
///
/// # Errors
/// Fails only when writing a response fails.
#[cfg(pdfium)]
pub fn serve(input: impl BufRead, output: impl Write) -> io::Result<()> {
    match binding::bind() {
        Ok(pdfium) => serve_with(&pdfium, input, output),
        Err(error) => {
            let message = unavailable_message(&error.to_string());
            // The host copies stderr into its debug log. A failed write there must not stop the
            // viewer from answering, so its result is ignored.
            writeln!(io::stderr().lock(), "{message}").ok();
            serve_error(&message, input, output)
        }
    }
}

/// Reads requests line by line and answers each one with an error, because this platform has no
/// PDFium build yet. Returns on `close` or end of input.
///
/// # Errors
/// Fails only when writing a response fails.
#[cfg(not(pdfium))]
pub fn serve(input: impl BufRead, output: impl Write) -> io::Result<()> {
    serve_error(
        "The PDF Viewer is not available on this platform yet",
        input,
        output,
    )
}

/// [`serve`] with an already bound PDFium.
///
/// # Errors
/// Fails only when writing a response fails.
#[cfg(pdfium)]
pub fn serve_with(pdfium: &Pdfium, input: impl BufRead, output: impl Write) -> io::Result<()> {
    let mut session = Session::new(pdfium);
    answer_requests(input, output, |request| session.handle(request))
}

/// The error every request gets when PDFium could not be bound, with the reason it failed.
#[cfg(any(pdfium, test))]
fn unavailable_message(reason: &str) -> String {
    format!("PDFium could not be loaded: {reason}")
}

/// Answers every request with `message` until `close` or end of input.
fn serve_error(message: &str, input: impl BufRead, output: impl Write) -> io::Result<()> {
    answer_requests(input, output, |request| PagedResponse::Error {
        id: request.id(),
        message: message.into(),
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

    use super::{serve_error, unavailable_message};

    fn run(message: &str, input: &str) -> Result<Vec<PagedResponse>, Box<dyn Error>> {
        let mut output = Vec::new();
        serve_error(message, input.as_bytes(), &mut output)?;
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
        let responses = run(
            "unavailable",
            &format!("{open}\n\n   \nnot json\n{close}\n{open}\n"),
        )?;
        let ids: Vec<u64> = responses.iter().map(PagedResponse::id).collect();
        assert_eq!(ids, [7, 0]);
        Ok(())
    }

    #[test]
    fn unloadable_pdfium_answers_with_the_reason() -> Result<(), Box<dyn Error>> {
        let open = serde_json::to_string(&PagedRequest::Open {
            id: 4,
            source: "a.pdf".into(),
        })?;
        let text = r#"{"type":"text","id":5,"page":0}"#;
        let message = unavailable_message("memfd_create: Operation not permitted");
        let responses = run(&message, &format!("{open}\n{text}\n"))?;
        assert_eq!(responses.len(), 2);
        for (response, expected_id) in responses.iter().zip([4, 5]) {
            assert!(matches!(
                response,
                PagedResponse::Error { id, message }
                    if *id == expected_id
                        && message.starts_with("PDFium could not be loaded: ")
                        && message.contains("memfd_create: Operation not permitted")
            ));
        }
        Ok(())
    }

    #[cfg(not(pdfium))]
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
