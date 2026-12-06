//! Fake paged-document extension used only by the host runtime tests.
//!
//! Behavior is chosen by request values so tests need no environment:
//! - an `open` source starting with `password` fails like a protected PDF;
//! - `render` with `scale` 7 hangs, 8 exits, 9 writes a file of the wrong size;
//! - `text` for page 2 answers with a line larger than the 16 MiB limit.

use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::time::Duration;

use creso_extension_api::paged::{
    PageSize, PagedRequest, PagedResponse, SearchHit, TextChar, render_buffer_len,
};

const PAGE: PageSize = PageSize {
    width: 100.0,
    height: 200.0,
};
const PAGES: u32 = 3;

/// Writes the render file; `None` means "exit now".
fn render(request: PagedRequest) -> io::Result<Option<PagedResponse>> {
    let PagedRequest::Render {
        id,
        rotation,
        scale,
        clip,
        output,
        ..
    } = request
    else {
        return Ok(None);
    };
    if (scale - 7.0).abs() < f32::EPSILON {
        std::thread::sleep(Duration::from_secs(60));
    }
    if (scale - 8.0).abs() < f32::EPSILON {
        return Ok(None);
    }
    let size = PAGE.rotated(rotation);
    let rounded = |value: f32| format!("{:.0}", value * scale).parse().unwrap_or(1);
    let (width, height) = clip.map_or_else(
        || (rounded(size.width), rounded(size.height)),
        |clip| (clip.width, clip.height),
    );
    let mut bytes = render_buffer_len(width, height).unwrap_or(0);
    if (scale - 9.0).abs() < f32::EPSILON {
        bytes -= 4;
    }
    std::fs::write(output, vec![0xFF; usize::try_from(bytes).unwrap_or(0)])?;
    Ok(Some(PagedResponse::Rendered { id, width, height }))
}

fn main() -> io::Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    let mut source = PathBuf::new();
    for line in stdin.lock().lines() {
        let line = line?;
        let Ok(request) = serde_json::from_str::<PagedRequest>(&line) else {
            return Ok(());
        };
        let response = match request {
            PagedRequest::Close { .. } => return Ok(()),
            PagedRequest::Open { id, source: path } => {
                source = path;
                if std::fs::read(&source)?.starts_with(b"password") {
                    PagedResponse::Error {
                        id,
                        message: "This PDF is password-protected".into(),
                    }
                } else {
                    PagedResponse::Opened {
                        id,
                        pages: vec![PAGE; PAGES as usize],
                    }
                }
            }
            request @ PagedRequest::Render { .. } => match render(request)? {
                Some(response) => response,
                None => return Ok(()),
            },
            PagedRequest::Text { id, page } => {
                if page == 2 {
                    let huge = "x".repeat(17 * 1024 * 1024);
                    writeln!(
                        stdout,
                        "{{\"type\":\"text\",\"id\":{id},\"chars\":\"{huge}\"}}"
                    )?;
                    stdout.flush()?;
                    continue;
                }
                PagedResponse::Text {
                    id,
                    chars: vec![
                        TextChar {
                            c: 'H',
                            rect: Some([10.0, 10.0, 18.0, 22.0]),
                        },
                        TextChar {
                            c: 'i',
                            rect: Some([18.0, 10.0, 22.0, 22.0]),
                        },
                    ],
                }
            }
            PagedRequest::Search {
                id,
                start_page,
                max_pages,
                ..
            } => {
                let end = start_page.saturating_add(max_pages).min(PAGES);
                PagedResponse::Matches {
                    id,
                    hits: (start_page..end)
                        .map(|page| SearchHit {
                            page,
                            start: 0,
                            len: 2,
                        })
                        .collect(),
                    next_page: (end < PAGES).then_some(end),
                }
            }
            PagedRequest::Save {
                id, output, pages, ..
            } => {
                let mut bytes = std::fs::read(&source)?;
                bytes.extend_from_slice(format!("|saved {} pages", pages.len()).as_bytes());
                std::fs::write(output, bytes)?;
                PagedResponse::Saved { id }
            }
        };
        serde_json::to_writer(&mut stdout, &response)?;
        stdout.write_all(b"\n")?;
        stdout.flush()?;
    }
    Ok(())
}
