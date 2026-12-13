//! The style table (`xl/styles.xml`): which cell formats are dates or bold, and new formats
//! derived for formatting edits. New fonts and formats are appended, so every existing index
//! keeps its meaning.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use quick_xml::events::Event;

use crate::numfmt::{NumberKind, builtin_kind, code_kind};
use crate::xml::{self, Span};
use crate::{Refused, WorkbookError};

/// Bold, italic, and underline of a cell's font.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct FontLook {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

/// A font of the table: its element and look.
#[derive(Debug, Clone)]
struct Font {
    span: Span,
    look: FontLook,
}

/// A cell format (`<xf>` in `cellXfs`).
#[derive(Debug, Clone)]
struct Xf {
    /// The start tag and the whole element.
    tag: Span,
    span: Span,
    num_fmt: u32,
    font: u32,
}

/// A container element (`fonts`, `cellXfs`): its start tag and where its end tag starts.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Container {
    pub(crate) tag: Span,
    pub(crate) end: u32,
}

/// The parsed style table of a workbook.
#[derive(Debug, Clone, Default)]
pub(crate) struct Styles {
    xml: Arc<str>,
    num_fmts: HashMap<u32, NumberKind>,
    fonts: Vec<Font>,
    xfs: Vec<Xf>,
    pub(crate) fonts_container: Option<Container>,
    pub(crate) xfs_container: Option<Container>,
    /// The namespace prefix of the style elements (`x:` or empty).
    prefix: String,
}

/// What a derived format changes about its base format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct StyleKey {
    pub(crate) base: u32,
    pub(crate) look: Option<FontLook>,
    pub(crate) num_fmt: Option<u32>,
}

/// Fonts and formats added by edits, appended after the existing ones when saving.
#[derive(Debug, Clone, Default)]
pub(crate) struct StyleEdits {
    pub(crate) fonts: Vec<(String, FontLook)>,
    pub(crate) xfs: Vec<(String, u32, u32)>,
    cache: HashMap<StyleKey, u32>,
}

impl StyleEdits {
    pub(crate) const fn is_empty(&self) -> bool {
        self.xfs.is_empty()
    }
}

impl Styles {
    /// A table with format 0 (general) followed by one format per number format id in `ids`,
    /// for workbooks without a style table of their own (`.xls`).
    pub(crate) fn for_dates(ids: impl IntoIterator<Item = u32>) -> Self {
        let plain = |num_fmt| Xf {
            tag: Span::default(),
            span: Span::default(),
            num_fmt,
            font: 0,
        };
        let mut styles = Self::default();
        styles.xfs.push(plain(0));
        styles.xfs.extend(ids.into_iter().map(plain));
        styles
    }

    /// Parses `styles.xml`.
    ///
    /// # Errors
    /// [`WorkbookError::Invalid`] for malformed XML.
    pub(crate) fn parse(text: String) -> Result<Self, WorkbookError> {
        let mut styles = Self::default();
        let xml: Arc<str> = Arc::from(text);
        let mut reader = xml::reader(&xml);
        let mut stack: Vec<String> = Vec::new();
        // The `<font>` being read: where it starts and its look so far.
        let mut font: Option<(Span, FontLook)> = None;
        loop {
            let (event, span) = xml::next(&mut reader, "styles")?;
            match event {
                Event::Start(start) => {
                    let name = xml::tag_name(&start).to_owned();
                    match (stack.last().map(String::as_str), name.as_str()) {
                        (Some("styleSheet"), "fonts") => {
                            xml::prefix(start.name().0).clone_into(&mut styles.prefix);
                            styles.fonts_container = Some(Container { tag: span, end: 0 });
                        }
                        (Some("styleSheet"), "cellXfs") => {
                            styles.xfs_container = Some(Container { tag: span, end: 0 });
                        }
                        (Some("fonts"), "font") => font = Some((span, FontLook::default())),
                        (Some("cellXfs"), "xf") => styles.push_xf(&start, span),
                        (Some("font"), child) => font_child(&mut font, child, &start),
                        _ => {}
                    }
                    stack.push(name);
                }
                Event::Empty(start) => {
                    match (stack.last().map(String::as_str), xml::tag_name(&start)) {
                        (Some("numFmts"), "numFmt") => {
                            let id = xml::attr(&start, "numFmtId").and_then(|id| id.parse().ok());
                            let code = xml::attr(&start, "formatCode").unwrap_or_default();
                            if let Some(id) = id {
                                styles.num_fmts.insert(id, code_kind(&code));
                            }
                        }
                        (Some("fonts"), "font") => styles.fonts.push(Font {
                            span,
                            look: FontLook::default(),
                        }),
                        (Some("cellXfs"), "xf") => styles.push_xf(&start, span),
                        (Some("font"), child) => font_child(&mut font, child, &start),
                        _ => {}
                    }
                }
                Event::End(_) => {
                    let name = stack.pop().unwrap_or_default();
                    match (stack.last().map(String::as_str), name.as_str()) {
                        (Some("styleSheet"), "fonts") => {
                            if let Some(container) = styles.fonts_container.as_mut() {
                                container.end = span.start;
                            }
                        }
                        (Some("styleSheet"), "cellXfs") => {
                            if let Some(container) = styles.xfs_container.as_mut() {
                                container.end = span.start;
                            }
                        }
                        (Some("fonts"), "font") => {
                            if let Some((start, look)) = font.take() {
                                styles.fonts.push(Font {
                                    span: Span {
                                        start: start.start,
                                        end: span.end,
                                    },
                                    look,
                                });
                            }
                        }
                        (Some("cellXfs"), "xf") => {
                            if let Some(xf) = styles.xfs.last_mut() {
                                xf.span.end = span.end;
                            }
                        }
                        _ => {}
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
        styles.xml = xml;
        Ok(styles)
    }

    fn push_xf(&mut self, start: &quick_xml::events::BytesStart<'_>, tag: Span) {
        self.xfs.push(Xf {
            tag,
            span: tag,
            num_fmt: xml::attr(start, "numFmtId")
                .and_then(|id| id.parse().ok())
                .unwrap_or(0),
            font: xml::attr(start, "fontId")
                .and_then(|id| id.parse().ok())
                .unwrap_or(0),
        });
    }

    /// The number format kind and font look of cell format `xf` (with derived formats).
    pub(crate) fn look(&self, edits: &StyleEdits, xf: u32) -> (NumberKind, FontLook) {
        let (num_fmt, font) = self.xf_parts(edits, xf);
        let kind = self
            .num_fmts
            .get(&num_fmt)
            .copied()
            .unwrap_or_else(|| builtin_kind(num_fmt));
        (kind, self.font_look(edits, font))
    }

    fn xf_parts(&self, edits: &StyleEdits, xf: u32) -> (u32, u32) {
        let index = xf as usize;
        if let Some(xf) = self.xfs.get(index) {
            return (xf.num_fmt, xf.font);
        }
        edits
            .xfs
            .get(index.wrapping_sub(self.xfs.len()))
            .map_or((0, 0), |(_, num_fmt, font)| (*num_fmt, *font))
    }

    fn font_look(&self, edits: &StyleEdits, font: u32) -> FontLook {
        let index = font as usize;
        self.fonts.get(index).map_or_else(
            || {
                edits
                    .fonts
                    .get(index.wrapping_sub(self.fonts.len()))
                    .map_or_default(|(_, look)| *look)
            },
            |font| font.look,
        )
    }

    /// The format index for `key`, adding a font and format to `edits` when needed.
    ///
    /// # Errors
    /// [`Refused`] when the workbook has no style table to extend.
    pub(crate) fn derive(&self, edits: &mut StyleEdits, key: StyleKey) -> Result<u32, Refused> {
        if let Some(&index) = edits.cache.get(&key) {
            return Ok(index);
        }
        if self.fonts_container.is_none() || self.xfs_container.is_none() {
            return Err(Refused::new(
                "This workbook has no style table, so its cells cannot be formatted here.",
            ));
        }
        let (base_fmt, base_font) = self.xf_parts(edits, key.base);
        let font = match key.look {
            Some(look) if look != self.font_look(edits, base_font) => {
                let xml = self.font_xml(edits, base_font, look);
                edits.fonts.push((xml, look));
                to_u32(self.fonts.len() + edits.fonts.len() - 1)
            }
            _ => base_font,
        };
        let num_fmt = key.num_fmt.unwrap_or(base_fmt);
        if font == base_font && num_fmt == base_fmt {
            return Ok(key.base);
        }
        let mut tag = self.xf_tag(edits, key.base);
        if font != base_font {
            tag = set(&tag, "fontId", &font.to_string());
            tag = set(&tag, "applyFont", "1");
        }
        if num_fmt != base_fmt {
            tag = set(&tag, "numFmtId", &num_fmt.to_string());
            tag = set(&tag, "applyNumberFormat", "1");
        }
        edits.xfs.push((tag, num_fmt, font));
        let index = to_u32(self.xfs.len() + edits.xfs.len() - 1);
        edits.cache.insert(key, index);
        Ok(index)
    }

    /// The whole `<xf>` element of format `xf` (a plain default when unknown).
    fn xf_tag(&self, edits: &StyleEdits, xf: u32) -> String {
        let index = xf as usize;
        if let Some(xf) = self.xfs.get(index) {
            let element = xf.span.text(&self.xml);
            if !element.is_empty() {
                return element.to_owned();
            }
            return xf.tag.text(&self.xml).to_owned();
        }
        edits
            .xfs
            .get(index.wrapping_sub(self.xfs.len()))
            .map_or_else(
                || format!("<{}xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/>", self.prefix),
                |(xml, _, _)| xml.clone(),
            )
    }

    /// A copy of font `font` with bold, italic, and underline as `look` says.
    fn font_xml(&self, edits: &StyleEdits, font: u32, look: FontLook) -> String {
        let index = font as usize;
        let (base, current) = self.fonts.get(index).map_or_else(
            || {
                edits
                    .fonts
                    .get(index.wrapping_sub(self.fonts.len()))
                    .map_or_else(
                        || (format!("<{}font/>", self.prefix), FontLook::default()),
                        |(xml, look)| (xml.clone(), *look),
                    )
            },
            |font| (font.span.text(&self.xml).to_owned(), font.look),
        );
        restyle_font(&base, current, look, &self.prefix)
    }

    /// The original style table text.
    pub(crate) fn xml(&self) -> &str {
        &self.xml
    }

    pub(crate) const fn font_count(&self) -> usize {
        self.fonts.len()
    }

    pub(crate) const fn xf_count(&self) -> usize {
        self.xfs.len()
    }
}

/// Records a child of the font being read (`b`, `i`, `u`).
fn font_child(
    font: &mut Option<(Span, FontLook)>,
    child: &str,
    start: &quick_xml::events::BytesStart<'_>,
) {
    let Some((_, look)) = font.as_mut() else {
        return;
    };
    let value = xml::attr(start, "val");
    let on = !matches!(value.as_deref(), Some("0" | "false"));
    match child {
        "b" => look.bold = on,
        "i" => look.italic = on,
        "u" => look.underline = value.as_deref() != Some("none"),
        _ => {}
    }
}

fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// `tag` (a whole element) with attribute `name` of its start tag set to `value`.
fn set(element: &str, name: &str, value: &str) -> String {
    let tag_end = element.find('>').map_or(element.len(), |end| end + 1);
    let (tag, rest) = element.split_at(tag_end);
    xml::set_attr(tag, name, Some(value)).map_or_else(|| element.to_owned(), |tag| tag + rest)
}

/// `font` (a whole `<font>` element) with its `b`, `i`, and `u` children changed from
/// `current` to `wanted`. Children that do not change keep their text (a double underline
/// stays double).
fn restyle_font(font: &str, current: FontLook, wanted: FontLook, prefix: &str) -> String {
    let mut removals: Vec<std::ops::Range<usize>> = Vec::new();
    let mut reader = xml::reader(font);
    let mut depth = 0usize;
    while let Ok((event, span)) = xml::next(&mut reader, "font") {
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth = depth.saturating_sub(1),
            Event::Empty(start) if depth == 1 => {
                let change = match xml::tag_name(&start) {
                    "b" => current.bold != wanted.bold || !wanted.bold,
                    "i" => current.italic != wanted.italic || !wanted.italic,
                    "u" => current.underline != wanted.underline || !wanted.underline,
                    _ => false,
                };
                if change {
                    removals.push(span.range());
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let mut out = String::with_capacity(font.len() + 16);
    let mut last = 0;
    for range in removals {
        out.push_str(font.get(last..range.start).unwrap_or_default());
        last = range.end;
    }
    out.push_str(font.get(last..).unwrap_or_default());
    let mut added = String::new();
    for (on, was, name) in [
        (wanted.bold, current.bold, "b"),
        (wanted.italic, current.italic, "i"),
        (wanted.underline, current.underline, "u"),
    ] {
        if on && !was {
            let _ = write!(added, "<{prefix}{name}/>");
        }
    }
    if added.is_empty() {
        return out;
    }
    let tag_end = out.find('>').map_or(out.len(), |end| end + 1);
    let (tag, rest) = out.split_at(tag_end);
    if tag.ends_with("/>") {
        format!("{}{added}</{prefix}font>", xml::opening(tag))
    } else {
        format!("{tag}{added}{rest}")
    }
}

#[cfg(test)]
mod tests;
