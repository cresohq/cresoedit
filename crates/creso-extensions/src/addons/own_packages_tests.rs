//! Our own extensions, as packages, in this editor. Their source and tests live in
//! `cresohq/cresoedit-extensions`; `.github/workflows/own-extensions.yml` runs this test.
//!
//! `CRESO_EXTENSION_PACKAGES` names a folder with their ZIPs. Without it, the test downloads the
//! published ones from the signed catalog.

use std::error::Error;
use std::path::Path;
use std::sync::Arc;

use creso_extension_api::editors::{Cell, Input, Selection};
use creso_extension_api::language::FormatColorParams;
use tempfile::tempdir;

use super::{AddonRuntime, AddonStore, NativeExtension, StoreCatalog};
use crate::editors::{ExtensionEditors, OpenDocument, TextSync, TileRequest};
use crate::language_tools::{DocumentInfo, LanguageTools};
use crate::session::SessionRegistry;
use crate::views::LiveViews;

type TestResult = Result<(), Box<dyn Error>>;

const IDS: [&str; 7] = [
    "creso.color-picker",
    "creso.github-stars",
    "creso.hex-editor",
    "creso.image-editor",
    "creso.joplin",
    "creso.pdf-viewer",
    "creso.tables",
];

fn install(store: &AddonStore) -> TestResult {
    if let Some(folder) = std::env::var_os("CRESO_EXTENSION_PACKAGES") {
        for entry in std::fs::read_dir(folder)? {
            let path = entry?.path();
            if path.extension().is_some_and(|extension| extension == "zip") {
                store.install_trusted_local(&path)?;
            }
        }
        return Ok(());
    }
    let catalog = StoreCatalog::fetch()?;
    for id in IDS {
        // Newest first: what a user of this editor gets.
        let release = catalog
            .releases()
            .iter()
            .find(|release| release.manifest.id == id && release.manifest.compatible())
            .ok_or_else(|| format!("{id} is not published for this editor"))?;
        store.install(&catalog, release)?;
    }
    Ok(())
}

fn open(
    id: &str,
    extension: &NativeExtension,
    editor: &str,
    path: &Path,
) -> Result<OpenDocument, Box<dyn Error>> {
    let editors = ExtensionEditors::new(
        1,
        id,
        extension.session_program(),
        extension.editors(),
        Arc::new(SessionRegistry::default()),
    );
    Ok(editors.open(editor, &path.to_string_lossy())?.0)
}

const fn at(row: u64, column: u16) -> Selection {
    Selection::new(Cell { row, column })
}

fn shown(document: &OpenDocument, row: u64) -> Result<String, Box<dyn Error>> {
    let rows = document.rows(row, 1)?;
    let cells = rows.rows.first().ok_or("no row")?.cells.iter();
    Ok(cells
        .map(|cell| cell.text.as_str())
        .collect::<Vec<_>>()
        .join("|"))
}

fn draws(document: &OpenDocument) -> TestResult {
    let tile = document.tile(TileRequest {
        page: 0,
        scale: 1.0,
        x: 0,
        y: 0,
        width: 8,
        height: 8,
    })?;
    assert_eq!(tile.bgra.len(), 8 * 8 * 4);
    assert!(tile.bgra.iter().any(|&byte| byte != 0), "an empty tile");
    Ok(())
}

fn hex_editor(id: &str, extension: &NativeExtension, folder: &Path) -> TestResult {
    let path = folder.join("data.bin");
    std::fs::write(&path, [0_u8, 1, 2, 3])?;
    let document = open(id, extension, "hex", &path)?;
    assert!(shown(&document, 0)?.contains("03"));
    // Every key press is one digit.
    for _ in 0..2 {
        document.input(Input::text("f"), at(0, 0), 20)?;
    }
    assert_eq!(document.save(None)?.dirty, Some(false));
    assert_eq!(std::fs::read(&path)?, [0xff, 1, 2, 3]);
    Ok(())
}

fn tables(id: &str, extension: &NativeExtension, folder: &Path) -> TestResult {
    let document = open(id, extension, "table", &folder.join("cities.csv"))?;
    let text = creso_core::Rope::from("city,country\nKöln,DE\n");
    document.sync_text(1, &TextSync::Snapshot(text))?;
    let rows = document.rows(0, 10)?;
    assert!(
        rows.rows
            .iter()
            .any(|row| row.cells.iter().any(|cell| cell.text == "Köln")),
        "{rows:?}"
    );
    Ok(())
}

fn image_editor(id: &str, extension: &NativeExtension, folder: &Path) -> TestResult {
    let path = folder.join("red.png");
    image::RgbImage::from_pixel(16, 16, image::Rgb([255, 0, 0])).save(&path)?;
    draws(&open(id, extension, "image", &path)?)
}

fn pdf_viewer(id: &str, extension: &NativeExtension, folder: &Path) -> TestResult {
    let path = folder.join("page.pdf");
    std::fs::write(
        &path,
        "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
         2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
         3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]>>endobj\n\
         trailer<</Root 1 0 R>>\n%%EOF\n",
    )?;
    draws(&open(id, extension, "pdf", &path)?)
}

fn color_picker(id: &str, extension: &NativeExtension) -> TestResult {
    let tools = LanguageTools::new(
        1,
        id,
        extension.session_program(),
        extension.language_tools(),
        Arc::default(),
    )?;
    let found = tools
        .color_tool_for("theme.css", "css")
        .ok_or("no color tool for CSS")?;
    let info = DocumentInfo {
        path: "/theme.css".into(),
        language: "css".into(),
        project: None,
    };
    let original = "é #0f0 rgba(1, 2, 3, 0.5)";
    let report = tools.open(7, &found.tool, &info, 1, &original.into(), None)?;
    let colors = report.colors.ok_or("expected colors")?;
    assert_eq!(colors.len(), 2);
    let first = colors.first().ok_or("missing color")?;
    assert_eq!(first.rgba, [0, 255, 0, 255]);
    assert_eq!(original.get(first.range.clone()), Some("#0f0"));
    for (literal, rgba, expected) in [
        ("#0f0", [255, 0, 0, 255], "#f00"),
        (
            "rgba(1, 2, 3, 0.5)",
            [255, 0, 0, 128],
            "rgba(255, 0, 0, 0.502)",
        ),
    ] {
        let params = FormatColorParams::new(&found.tool, literal, rgba);
        assert_eq!(
            tools.format_color(7, 1, &params)?.as_deref(),
            Some(expected)
        );
    }
    tools.stop();
    Ok(())
}

fn github_stars(id: &str, extension: &NativeExtension) -> TestResult {
    let views = LiveViews::new(
        1,
        id,
        extension.session_program(),
        extension.views(),
        extension.topics(),
        Arc::default(),
    )?;
    assert!(views.set_visible("stars", true));
    // Without a project there is nothing to count, but the program has to answer.
    views.render("stars")?;
    views.stop();
    Ok(())
}

fn joplin(extension: &NativeExtension) -> TestResult {
    let sidebar = extension.sidebar().ok_or("no sidebar")?;
    assert!(sidebar.credential_help.is_some() && sidebar.document_management);
    // Starting it needs a running Joplin; unpacking the program does not.
    assert!(extension.executable()?.is_file());
    Ok(())
}

#[test]
#[ignore = "needs our extensions: CRESO_EXTENSION_PACKAGES or the network"]
fn our_extensions_work_in_this_editor() -> TestResult {
    let store_folder = tempdir()?;
    let files = tempdir()?;
    let store = AddonStore {
        directory: store_folder.path().to_owned(),
        bundled_color: None,
    };
    install(&store)?;
    let inventory = store.inventory()?;
    assert!(inventory.errors.is_empty(), "{:?}", inventory.errors);
    for id in IDS {
        let addon = inventory
            .installed
            .iter()
            .find(|addon| addon.manifest.id == id)
            .ok_or_else(|| format!("{id} is missing"))?;
        let Some(AddonRuntime::Extension(extension)) = &addon.runtime else {
            return Err(format!("{id} does not run").into());
        };
        match id {
            "creso.color-picker" => color_picker(id, extension),
            "creso.github-stars" => github_stars(id, extension),
            "creso.hex-editor" => hex_editor(id, extension, files.path()),
            "creso.image-editor" => image_editor(id, extension, files.path()),
            "creso.joplin" => joplin(extension),
            "creso.pdf-viewer" => pdf_viewer(id, extension, files.path()),
            _ => tables(id, extension, files.path()),
        }
        .map_err(|error| format!("{id} {}: {error}", addon.manifest.version))?;
    }
    Ok(())
}
