use std::error::Error;
use std::path::Path;

use creso_extension_api::paged::{
    Markup, MarkupColor, PageRotation, PageSize, PagedRequest, PagedResponse, RenderClip, SavePage,
    TextChar,
};
use pdfium_render::prelude::Pdfium;

use super::{Session, serve_with};

mod colors;

type TestResult = Result<(), Box<dyn Error>>;
type Check = fn(&Pdfium, &Path) -> TestResult;

/// PDFium binds once per process, so one test runs every PDFium check in turn.
#[test]
fn pdfium_fixture_suite() -> TestResult {
    let pdfium = super::binding::bind()?;
    // Embedded rather than read from the source tree: a test binary reused from another
    // checkout sharing `target/` would point at that checkout's (possibly deleted) folder.
    let dir = tempfile::tempdir()?;
    let fixture = dir.path().join("sample.pdf");
    std::fs::write(&fixture, include_bytes!("../tests/fixtures/sample.pdf"))?;
    let checks: [(&str, Check); 7] = [
        ("open", opens_pages_in_displayed_orientation),
        ("render", renders_opaque_bgra_with_rotation_and_tiles),
        ("colors", colors::renders_bgra_channels_in_order),
        ("text", text_boxes_use_the_displayed_crop_box_space),
        ("search", search_hits_index_the_text_chars_in_chunks),
        ("save", saves_reordered_rotated_pages_with_highlights),
        ("serve", serve_answers_with_ids_and_stops_on_close_or_eof),
    ];
    for (name, check) in checks {
        check(&pdfium, &fixture).map_err(|error| format!("{name}: {error}"))?;
    }
    Ok(())
}

fn with_session(pdfium: &Pdfium, test: impl FnOnce(&mut Session<'_>) -> TestResult) -> TestResult {
    let mut session = Session::new(pdfium);
    test(&mut session)
}

fn open(session: &mut Session<'_>, path: &Path) -> Result<Vec<PageSize>, Box<dyn Error>> {
    match session.handle(PagedRequest::Open {
        id: 1,
        source: path.to_owned(),
    }) {
        PagedResponse::Opened { id: 1, pages } => Ok(pages),
        other => Err(format!("unexpected {other:?}").into()),
    }
}

fn text(session: &mut Session<'_>, page: u32) -> Result<Vec<TextChar>, Box<dyn Error>> {
    match session.handle(PagedRequest::Text { id: 2, page }) {
        PagedResponse::Text { chars, .. } => Ok(chars),
        other => Err(format!("unexpected {other:?}").into()),
    }
}

fn first_rect(chars: &[TextChar], c: char) -> Result<[f32; 4], Box<dyn Error>> {
    chars
        .iter()
        .find(|entry| entry.c == c)
        .and_then(|entry| entry.rect)
        .ok_or_else(|| format!("no box for {c}").into())
}

fn opens_pages_in_displayed_orientation(pdfium: &Pdfium, fixture: &Path) -> TestResult {
    with_session(pdfium, |session| {
        let pages = open(session, fixture)?;
        let sizes: Vec<_> = pages.iter().map(|page| (page.width, page.height)).collect();
        assert_eq!(sizes, [(200.0, 100.0), (100.0, 200.0), (200.0, 100.0)]);
        let dir = tempfile::tempdir()?;
        let broken = dir.path().join("broken.pdf");
        std::fs::write(&broken, b"not a pdf")?;
        let response = session.handle(PagedRequest::Open {
            id: 5,
            source: broken,
        });
        assert!(matches!(response, PagedResponse::Error { id: 5, .. }));
        Ok(())
    })
}

fn renders_opaque_bgra_with_rotation_and_tiles(pdfium: &Pdfium, fixture: &Path) -> TestResult {
    with_session(pdfium, |session| {
        open(session, fixture)?;
        let dir = tempfile::tempdir()?;
        let output = dir.path().join("render");
        let mut render = |rotation, scale, clip| {
            session.handle(PagedRequest::Render {
                id: 3,
                page: 0,
                rotation,
                scale,
                clip,
                output: output.clone(),
            })
        };
        assert_eq!(
            render(PageRotation::None, 2.0, None),
            PagedResponse::Rendered {
                id: 3,
                width: 400,
                height: 200
            }
        );
        let pixels = std::fs::read(&output)?;
        assert_eq!(pixels.len(), 400 * 200 * 4);
        assert!(pixels.iter().skip(3).step_by(4).all(|alpha| *alpha == 255));
        assert!(pixels.iter().any(|byte| *byte < 128), "text is drawn");
        assert_eq!(
            render(PageRotation::Clockwise, 1.0, None),
            PagedResponse::Rendered {
                id: 3,
                width: 100,
                height: 200
            }
        );
        let tile = RenderClip {
            x: 100,
            y: 50,
            width: 64,
            height: 32,
        };
        assert_eq!(
            render(PageRotation::None, 2.0, Some(tile)),
            PagedResponse::Rendered {
                id: 3,
                width: 64,
                height: 32
            }
        );
        assert_eq!(std::fs::read(&output)?.len(), 64 * 32 * 4);
        let outside = RenderClip { x: 390, ..tile };
        assert!(matches!(
            render(PageRotation::None, 2.0, Some(outside)),
            PagedResponse::Error { .. }
        ));
        Ok(())
    })
}

fn text_boxes_use_the_displayed_crop_box_space(pdfium: &Pdfium, fixture: &Path) -> TestResult {
    with_session(pdfium, |session| {
        open(session, fixture)?;
        let first = text(session, 0)?;
        let joined: String = first.iter().map(|entry| entry.c).collect();
        assert!(joined.starts_with("Hello PDF world"), "{joined:?}");
        assert!(joined.contains("Second line hello"), "{joined:?}");
        // Baseline at y = 70 on a 100 pt high page is 30 pt from the top.
        let h = first_rect(&first, 'H')?;
        assert!(
            (9.0..12.0).contains(&h[0]) && (25.0..36.0).contains(&h[3]),
            "{h:?}"
        );

        // /Rotate 90: user (10, 70) is displayed at (70, 10).
        let rotated = first_rect(&text(session, 1)?, 'R')?;
        assert!((8.0..12.0).contains(&rotated[1]), "{rotated:?}");
        assert!((55.0..75.0).contains(&rotated[0]), "{rotated:?}");

        // CropBox [50 50 250 150]: user (60, 120) is displayed at (10, 30).
        let cropped = first_rect(&text(session, 2)?, 'C')?;
        assert!((9.0..12.0).contains(&cropped[0]) && (25.0..36.0).contains(&cropped[3]));
        Ok(())
    })
}

fn search_hits_index_the_text_chars_in_chunks(pdfium: &Pdfium, fixture: &Path) -> TestResult {
    with_session(pdfium, |session| {
        open(session, fixture)?;
        let chars = text(session, 0)?;
        let search = |session: &mut Session<'_>, query: &str, match_case, max_pages| {
            session.handle(PagedRequest::Search {
                id: 4,
                query: query.into(),
                match_case,
                start_page: 0,
                max_pages,
            })
        };
        let PagedResponse::Matches {
            hits, next_page, ..
        } = search(session, "hello", false, 16)
        else {
            return Err("expected matches".into());
        };
        assert_eq!(hits.len(), 2);
        assert_eq!(next_page, None);
        for hit in &hits {
            let found: String = chars
                .iter()
                .skip(hit.start as usize)
                .take(hit.len as usize)
                .map(|entry| entry.c.to_ascii_lowercase())
                .collect();
            assert_eq!(found, "hello");
        }
        let PagedResponse::Matches {
            hits, next_page, ..
        } = search(session, "Hello", true, 1)
        else {
            return Err("expected matches".into());
        };
        assert_eq!((hits.len(), next_page), (1, Some(1)));
        Ok(())
    })
}

fn saves_reordered_rotated_pages_with_highlights(pdfium: &Pdfium, fixture: &Path) -> TestResult {
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("out.pdf");
    let kept = dir.path().join("kept.pdf");
    with_session(pdfium, |session| {
        open(session, fixture)?;
        let highlight = Markup::Highlight {
            page: 0,
            quads: vec![[10.0, 18.0, 90.0, 32.0], [10.0, 38.0, 60.0, 52.0]],
            color: MarkupColor([255, 215, 54]),
        };
        let response = session.handle(PagedRequest::Save {
            id: 6,
            output: output.clone(),
            pages: vec![
                SavePage {
                    source: 2,
                    rotation: PageRotation::None,
                },
                SavePage {
                    source: 0,
                    rotation: PageRotation::Clockwise,
                },
            ],
            markup: vec![highlight.clone()],
        });
        assert_eq!(response, PagedResponse::Saved { id: 6 });
        let response = session.handle(PagedRequest::Save {
            id: 7,
            output: kept.clone(),
            pages: vec![
                SavePage {
                    source: 0,
                    rotation: PageRotation::None,
                },
                SavePage {
                    source: 1,
                    rotation: PageRotation::Half,
                },
            ],
            markup: vec![highlight],
        });
        assert_eq!(response, PagedResponse::Saved { id: 7 });
        Ok(())
    })?;
    let saved = pdfium.load_pdf_from_file(&output, None)?;
    let pages: Vec<_> = saved.pages().iter().collect();
    let sizes: Vec<_> = pages
        .iter()
        .map(|page| (page.width().value, page.height().value))
        .collect();
    assert_eq!(sizes, [(200.0, 100.0), (100.0, 200.0)]);
    let annotations: Vec<_> = pages.iter().map(|page| page.annotations().len()).collect();
    assert_eq!(annotations, [0, 1]);
    let kept = pdfium.load_pdf_from_file(&kept, None)?;
    let sizes: Vec<_> = kept
        .pages()
        .iter()
        .map(|page| (page.width().value, page.height().value))
        .collect();
    // Page 2 (/Rotate 90) turned 180° more is still portrait.
    assert_eq!(sizes, [(200.0, 100.0), (100.0, 200.0)]);
    Ok(())
}

fn serve_answers_with_ids_and_stops_on_close_or_eof(pdfium: &Pdfium, fixture: &Path) -> TestResult {
    let open = serde_json::to_string(&PagedRequest::Open {
        id: 9,
        source: fixture.to_owned(),
    })?;
    let input = format!("{open}\nnot json\n{{\"type\":\"close\",\"id\":10}}\n{open}\n");
    let mut output = Vec::new();
    serve_with(pdfium, input.as_bytes(), &mut output)?;
    let lines: Vec<PagedResponse> = output
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(serde_json::from_slice)
        .collect::<Result<_, _>>()?;
    assert_eq!(lines.len(), 2, "nothing after close");
    assert!(matches!(
        lines.first(),
        Some(PagedResponse::Opened { id: 9, .. })
    ));
    assert!(matches!(
        lines.get(1),
        Some(PagedResponse::Error { id: 0, .. })
    ));
    let mut output = Vec::new();
    serve_with(pdfium, &b""[..], &mut output)?;
    assert_eq!(output, Vec::<u8>::new());
    Ok(())
}
