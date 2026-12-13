//! Opening an `.xlsx` package: the workbook part, its sheets, shared strings, styles, and the
//! content the grid does not show.

use std::collections::BTreeSet;
use std::sync::Arc;

use quick_xml::events::Event;

use crate::package::{self, Package, Relationship};
use crate::styles::Styles;
use crate::xml::{self, Span};
use crate::{SheetInfo, WorkbookError, strings};

/// Namespace of Strict Open XML spreadsheets, which are opened read-only.
const STRICT_NS: &str = "http://purl.oclc.org/ooxml/spreadsheetml/main";

/// Children of `<workbook>` that come after `<calcPr>` (where a new one is inserted).
const AFTER_CALC_PR: [&str; 9] = [
    "oleSize",
    "customWorkbookViews",
    "pivotCaches",
    "smartTagPr",
    "smartTagTypes",
    "webPublishing",
    "fileRecoveryPr",
    "webPublishObjects",
    "extLst",
];

/// Everything read from an `.xlsx` package when it opens.
#[derive(Debug, Clone)]
pub(crate) struct Xlsx {
    pub(crate) package: Package,
    pub(crate) workbook_part: String,
    pub(crate) workbook_xml: Arc<str>,
    /// `<calcPr>`'s start tag, or where a new one goes.
    pub(crate) calc_pr: Option<Span>,
    pub(crate) calc_pr_at: u32,
    pub(crate) prefix: String,
    pub(crate) rels_part: String,
    pub(crate) rels_xml: Arc<str>,
    /// The calculation chain part and its relationship element.
    pub(crate) calc_chain: Option<(String, Span)>,
    pub(crate) content_types: Arc<str>,
    /// The content-type override of the calculation chain.
    pub(crate) calc_chain_override: Option<Span>,
    pub(crate) styles_part: Option<String>,
    pub(crate) styles: Arc<Styles>,
    pub(crate) strings: Arc<[Arc<str>]>,
    /// Worksheet part of each sheet (`None` for chart and dialog sheets).
    pub(crate) parts: Vec<Option<String>>,
    pub(crate) defined_names: bool,
    /// Charts, pivot tables, or slicers anywhere (they may point at any sheet's rows).
    pub(crate) cross_sheet_objects: bool,
}

/// What the workbook part says.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags read from the file"
)]
#[derive(Debug, Default)]
struct WorkbookPart {
    sheets: Vec<(String, String, bool)>,
    date1904: bool,
    calc_on_load: bool,
    defined_names: bool,
    strict: bool,
    calc_pr: Option<Span>,
    calc_pr_at: Option<u32>,
    end: u32,
    prefix: String,
}

/// The result of opening a package.
pub(crate) struct Opened {
    pub(crate) xlsx: Xlsx,
    pub(crate) sheets: Vec<SheetInfo>,
    pub(crate) date1904: bool,
    pub(crate) calc_on_load: bool,
    pub(crate) read_only: Option<String>,
    pub(crate) unsupported: Vec<String>,
}

/// Opens an `.xlsx` or `.xlsm` package held in `bytes`.
///
/// # Errors
/// As [`Package::open`], or [`WorkbookError::Invalid`] when required parts are missing or
/// malformed.
pub(crate) fn open(bytes: Arc<[u8]>) -> Result<Opened, WorkbookError> {
    let package = Package::open(bytes)?;
    let root_rels = package
        .read_text("_rels/.rels")?
        .ok_or_else(|| WorkbookError::Invalid("the package has no relationships".into()))?;
    let workbook_part = package::parse_rels("", &root_rels)?
        .into_iter()
        .find(|rel| rel.kind == "officeDocument" && !rel.external)
        .map_or_else(|| "xl/workbook.xml".to_owned(), |rel| rel.target);
    let workbook_xml: Arc<str> = Arc::from(
        package
            .read_text(&workbook_part)?
            .ok_or_else(|| WorkbookError::Invalid("the package has no workbook part".into()))?,
    );
    let parsed = parse_workbook(&workbook_xml)?;
    let rels_part = package::rels_name(&workbook_part);
    let rels_xml: Arc<str> = Arc::from(package.read_text(&rels_part)?.unwrap_or_default());
    let rels = package::parse_rels(&workbook_part, &rels_xml)?;
    let target = |kind: &str| -> Option<&Relationship> {
        rels.iter().find(|rel| rel.kind == kind && !rel.external)
    };
    let strings: Arc<[Arc<str>]> = match target("sharedStrings") {
        Some(rel) => match package.read_text(&rel.target)? {
            Some(text) => strings::parse(&text)?.into(),
            None => Arc::from([]),
        },
        None => Arc::from([]),
    };
    let styles_part = target("styles").map(|rel| rel.target.clone());
    let styles = match &styles_part {
        Some(part) => match package.read_text(part)? {
            Some(text) => Styles::parse(text)?,
            None => Styles::default(),
        },
        None => Styles::default(),
    };
    let calc_chain = target("calcChain").map(|rel| (rel.target.clone(), rel.span));
    let content_types: Arc<str> = Arc::from(
        package
            .read_text("[Content_Types].xml")?
            .unwrap_or_default(),
    );
    let calc_chain_override = calc_chain
        .as_ref()
        .and_then(|(part, _)| find_override(&content_types, part));
    let mut unsupported = BTreeSet::new();
    let (sheets, parts) = list_sheets(&parsed.sheets, &rels, &mut unsupported);
    let names = package.names();
    collect_unsupported(&names, &mut unsupported);
    let cross_sheet_objects = names.iter().any(|name| {
        let name = name.to_ascii_lowercase();
        [
            "xl/charts/",
            "xl/pivottables/",
            "xl/pivotcache/",
            "xl/slicers/",
            "xl/externallinks/",
        ]
        .iter()
        .any(|folder| name.starts_with(folder))
    });
    let read_only = if parsed.strict {
        Some(
            "This workbook uses Strict Open XML, which CresoEdit can show but not save.".to_owned(),
        )
    } else if styles_part.is_none() {
        Some(
            "This workbook has no style table, which CresoEdit needs to save it safely.".to_owned(),
        )
    } else {
        None
    };
    let calc_pr_at = parsed.calc_pr_at.unwrap_or(parsed.end);
    Ok(Opened {
        sheets,
        date1904: parsed.date1904,
        calc_on_load: parsed.calc_on_load,
        read_only,
        unsupported: unsupported.into_iter().map(str::to_owned).collect(),
        xlsx: Xlsx {
            package,
            workbook_part,
            calc_pr: parsed.calc_pr,
            calc_pr_at,
            prefix: parsed.prefix,
            workbook_xml,
            rels_part,
            rels_xml,
            calc_chain,
            content_types,
            calc_chain_override,
            styles_part,
            styles: Arc::new(styles),
            strings,
            parts,
            defined_names: parsed.defined_names,
            cross_sheet_objects,
        },
    })
}

/// The worksheets of the workbook and their parts; chart, dialog, and macro sheets are
/// noted in `unsupported` instead.
fn list_sheets(
    entries: &[(String, String, bool)],
    rels: &[Relationship],
    unsupported: &mut BTreeSet<&'static str>,
) -> (Vec<SheetInfo>, Vec<Option<String>>) {
    let mut sheets = Vec::new();
    let mut parts = Vec::new();
    for (name, rel_id, hidden) in entries {
        let rel = rels.iter().find(|rel| &rel.id == rel_id);
        let Some(worksheet) = rel.filter(|rel| rel.kind == "worksheet" && !rel.external) else {
            unsupported.insert(match rel.map(|rel| rel.kind.as_str()) {
                Some("chartsheet") => "chart sheets",
                Some("macrosheet" | "intlMacrosheet") => "macro sheets",
                _ => "dialog sheets",
            });
            continue;
        };
        sheets.push(SheetInfo {
            name: name.clone(),
            hidden: *hidden,
        });
        parts.push(Some(worksheet.target.clone()));
    }
    (sheets, parts)
}

/// Content of the package the grid does not show (it is kept when saving).
fn collect_unsupported(names: &[String], out: &mut BTreeSet<&'static str>) {
    for name in names {
        let name = name.to_ascii_lowercase();
        let label = if name.starts_with("xl/charts/chart") {
            "charts"
        } else if name.starts_with("xl/media/") {
            "images"
        } else if name.starts_with("xl/drawings/drawing") {
            "drawings and shapes"
        } else if name.starts_with("xl/pivottables/") {
            "pivot tables"
        } else if name.ends_with("vbaproject.bin") {
            "macros (never run)"
        } else if name.starts_with("xl/comments") || name.starts_with("xl/threadedcomments/") {
            "comments"
        } else if name.starts_with("xl/externallinks/") {
            "links to other workbooks"
        } else if name.starts_with("xl/slicers/") || name.starts_with("xl/timelines/") {
            "slicers"
        } else if name == "xl/connections.xml" || name.starts_with("xl/querytables/") {
            "external data connections (never refreshed)"
        } else if name.starts_with("xl/richdata/") {
            "rich data types"
        } else if name.starts_with("xl/embeddings/") {
            "embedded objects"
        } else {
            continue;
        };
        out.insert(label);
    }
}

/// Parses the workbook part.
fn parse_workbook(text: &str) -> Result<WorkbookPart, WorkbookError> {
    let mut parsed = WorkbookPart::default();
    let mut reader = xml::reader(text);
    let mut depth = 0usize;
    loop {
        let (event, span) = xml::next(&mut reader, "workbook")?;
        let (start, empty) = match event {
            Event::Start(start) => (Some(start), false),
            Event::Empty(start) => (Some(start), true),
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    parsed.end = span.start;
                }
                (None, false)
            }
            Event::Eof => break,
            _ => (None, false),
        };
        if let Some(start) = start {
            {
                let name = xml::tag_name(&start);
                if depth == 0 {
                    xml::prefix(start.name().0).clone_into(&mut parsed.prefix);
                    parsed.strict = start
                        .attributes()
                        .flatten()
                        .any(|attr| attr.value == STRICT_NS);
                } else if depth == 1 {
                    match name {
                        "workbookPr" => parsed.date1904 = xml::flag(&start, "date1904"),
                        "calcPr" => {
                            parsed.calc_pr = Some(span);
                            parsed.calc_on_load = xml::flag(&start, "fullCalcOnLoad");
                        }
                        "definedNames" => parsed.defined_names = true,
                        name if AFTER_CALC_PR.contains(&name) && parsed.calc_pr_at.is_none() => {
                            parsed.calc_pr_at = Some(span.start);
                        }
                        _ => {}
                    }
                } else if depth == 2 && name == "sheet" {
                    let hidden = xml::attr(&start, "state").is_some_and(|state| state != "visible");
                    parsed.sheets.push((
                        xml::attr(&start, "name").unwrap_or_default(),
                        xml::attr(&start, "id").unwrap_or_default(),
                        hidden,
                    ));
                }
                if !empty {
                    depth += 1;
                }
            }
        }
    }
    Ok(parsed)
}

/// The `<Override>` element of `part` in the content types.
fn find_override(content_types: &str, part: &str) -> Option<Span> {
    let mut reader = xml::reader(content_types);
    let wanted = format!("/{}", part.trim_start_matches('/')).to_ascii_lowercase();
    loop {
        let (event, span) = xml::next(&mut reader, "content types").ok()?;
        match event {
            Event::Start(start) | Event::Empty(start) if xml::tag_name(&start) == "Override" => {
                if xml::attr(&start, "PartName")
                    .is_some_and(|name| name.to_ascii_lowercase() == wanted)
                {
                    return Some(span);
                }
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

/// The header rows of the tables of a sheet, read from its table parts.
///
/// # Errors
/// As [`Package::read_text`].
pub(crate) fn table_headers(
    package: &Package,
    sheet_part: &str,
) -> Result<Vec<crate::cellref::CellRange>, WorkbookError> {
    let Some(rels) = package.read_text(&package::rels_name(sheet_part))? else {
        return Ok(Vec::new());
    };
    let mut headers = Vec::new();
    for rel in package::parse_rels(sheet_part, &rels)? {
        if rel.kind != "table" || rel.external {
            continue;
        }
        let Some(table) = package.read_text(&rel.target)? else {
            continue;
        };
        let mut reader = xml::reader(&table);
        loop {
            let (event, _) = xml::next(&mut reader, "table")?;
            match event {
                Event::Start(start) | Event::Empty(start) if xml::tag_name(&start) == "table" => {
                    let header_rows: u32 = xml::attr(&start, "headerRowCount")
                        .and_then(|count| count.parse().ok())
                        .unwrap_or(1);
                    if let Some(mut range) = xml::attr(&start, "ref")
                        .and_then(|range| crate::cellref::CellRange::parse(&range))
                        .filter(|_| header_rows > 0)
                    {
                        range.bottom = range.top + header_rows - 1;
                        headers.push(range);
                    }
                    break;
                }
                Event::Eof => break,
                _ => {}
            }
        }
    }
    Ok(headers)
}
