//! Constructors and `with_…` methods of the language tool types.

use std::ops::Range;

use super::decorations::{
    DecorationItems, GutterIcon, GutterMark, Highlight, HintSide, InlineHint, Tone, Underline,
    UnderlineStyle,
};
use super::{
    ChangedParams, ColorDecoration, CompleteParams, CompletionItem, Completions, DecorationSet,
    Diagnostic, Excerpt, FileEdit, Fix, FormatColorParams, FormatParams, FormattedColor, Hover,
    HoverParams, Location, Locations, OpenedParams, PositionParams, RenameParams, Report,
    SavedParams, Severity, WorkspaceEdit,
};
use crate::editors::Replacement;

impl Excerpt {
    /// The `text` of `range`.
    pub fn new(range: Range<usize>, text: impl Into<String>) -> Self {
        Self {
            range,
            text: text.into(),
        }
    }
}

impl OpenedParams {
    /// The file `path` of `length` bytes opened with `tool`, without text or project.
    pub fn new(
        tool: impl Into<String>,
        path: impl Into<String>,
        language: impl Into<String>,
        length: usize,
    ) -> Self {
        Self {
            tool: tool.into(),
            path: path.into(),
            project: None,
            language: language.into(),
            length,
            text: None,
            visible: None,
            decorations: true,
            hidden_decorations: Vec::new(),
        }
    }
}

with!(OpenedParams {
    with_project(project: some String),
    with_text(text: some String),
    with_visible(visible: some Excerpt),
    with_decorations(decorations: copy bool),
    with_hidden_decorations(hidden_decorations: into Vec<String>),
});

impl super::Change {
    /// `range` replaced with `new_len` bytes, without the inserted text.
    pub const fn new(range: Range<usize>, new_len: usize) -> Self {
        Self {
            range,
            new_len,
            text: None,
        }
    }
}

with!(super::Change {
    with_text(text: some String),
});

impl ChangedParams {
    /// `changes` that leave a text of `length` bytes.
    pub const fn new(changes: Vec<super::Change>, length: usize) -> Self {
        Self {
            changes,
            length,
            text: None,
            visible: None,
        }
    }
}

with!(ChangedParams {
    with_text(text: some String),
    with_visible(visible: some Excerpt),
});

impl SavedParams {
    /// The file was saved to `path`.
    pub fn new(path: impl Into<String>) -> Self {
        Self { path: path.into() }
    }
}

impl HoverParams {
    /// The pointer rests at `offset`.
    pub const fn new(offset: usize) -> Self {
        Self { offset }
    }
}

impl Hover {
    /// Plain hover text.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            markdown: false,
        }
    }
}

with!(Hover {
    with_markdown(markdown: copy bool),
});

impl Fix {
    /// A quick fix named `title` that applies `edits`.
    pub fn new(title: impl Into<String>, edits: Vec<Replacement>) -> Self {
        Self {
            title: title.into(),
            edits,
        }
    }
}

impl Diagnostic {
    /// A problem in `range` without code or fixes.
    pub fn new(range: Range<usize>, severity: Severity, message: impl Into<String>) -> Self {
        Self {
            range,
            severity,
            message: message.into(),
            code: None,
            fixes: Vec::new(),
        }
    }
}

with!(Diagnostic {
    with_code(code: some String),
    with_fixes(fixes: into Vec<Fix>),
});

with!(Report {
    with_diagnostics(diagnostics: some Vec<Diagnostic>),
    with_colors(colors: some Vec<ColorDecoration>),
});

impl CompleteParams {
    /// A completion request at `offset`, whose line `line` starts at `line_start`.
    pub fn new(
        tool: impl Into<String>,
        path: impl Into<String>,
        language: impl Into<String>,
        offset: usize,
        length: usize,
        line_start: usize,
        line: impl Into<String>,
    ) -> Self {
        Self {
            tool: tool.into(),
            path: path.into(),
            language: language.into(),
            offset,
            length,
            line_start,
            line: line.into(),
            trigger: None,
        }
    }
}

with!(CompleteParams {
    with_trigger(trigger: some String),
});

with!(CompletionItem {
    with_detail(detail: some String),
    with_insert(insert: some String),
    with_cursor(cursor: opt usize),
    with_replace(replace: some Range<usize>),
});

impl Completions {
    /// An answer with `items`.
    pub const fn new(items: Vec<CompletionItem>) -> Self {
        Self { items }
    }
}

impl FormatParams {
    /// Format `text`, indented with `tab_size` columns (with tabs when `hard_tabs`).
    pub fn new(
        tool: impl Into<String>,
        path: impl Into<String>,
        language: impl Into<String>,
        text: impl Into<String>,
        tab_size: usize,
        hard_tabs: bool,
    ) -> Self {
        Self {
            tool: tool.into(),
            path: path.into(),
            language: language.into(),
            text: text.into(),
            tab_size,
            hard_tabs,
        }
    }
}

impl ColorDecoration {
    /// The color `rgba` of the literal in `range`.
    pub const fn new(range: Range<usize>, rgba: [u8; 4]) -> Self {
        Self { range, rgba }
    }
}

impl FormatColorParams {
    /// The user picked `rgba` for `literal`.
    pub fn new(tool: impl Into<String>, literal: impl Into<String>, rgba: [u8; 4]) -> Self {
        Self {
            tool: tool.into(),
            literal: literal.into(),
            rgba,
        }
    }
}

impl FormattedColor {
    /// The literal's replacement `text`.
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }
}

impl GutterMark {
    /// An `icon` in `tone` on `line`, without tooltip or id.
    pub const fn new(line: usize, icon: GutterIcon, tone: Tone) -> Self {
        Self {
            line,
            icon,
            tone,
            tooltip: None,
            id: None,
        }
    }
}

with!(GutterMark {
    with_tooltip(tooltip: some String),
    with_id(id: some String),
});

impl Highlight {
    /// A background of `tone` behind `range`.
    pub const fn new(range: Range<usize>, tone: Tone) -> Self {
        Self { range, tone }
    }
}

impl Underline {
    /// A solid underline of `tone` under `range`.
    pub const fn new(range: Range<usize>, tone: Tone) -> Self {
        Self {
            range,
            tone,
            style: UnderlineStyle::Solid,
        }
    }
}

with!(Underline {
    with_style(style: copy UnderlineStyle),
});

impl InlineHint {
    /// A hint `text` in `tone` after `offset`, without tooltip or id.
    pub fn new(offset: usize, text: impl Into<String>, tone: Tone) -> Self {
        Self {
            offset,
            text: text.into(),
            side: HintSide::After,
            tone,
            tooltip: None,
            id: None,
        }
    }
}

with!(InlineHint {
    with_side(side: copy HintSide),
    with_tooltip(tooltip: some String),
    with_id(id: some String),
});

impl DecorationSet {
    /// The set `id` with `items`, without title or command.
    pub fn new(id: impl Into<String>, items: DecorationItems) -> Self {
        Self {
            id: id.into(),
            title: None,
            command: None,
            items,
        }
    }
}

with!(DecorationSet {
    with_title(title: some String),
    with_command(command: some String),
});

impl PositionParams {
    /// A request at `offset` in the file `path`.
    pub fn new(tool: impl Into<String>, path: impl Into<String>, offset: usize) -> Self {
        Self {
            tool: tool.into(),
            path: path.into(),
            offset,
        }
    }
}

impl Location {
    /// `range` in the file `path`.
    pub fn new(path: impl Into<String>, range: Range<usize>) -> Self {
        Self {
            path: path.into(),
            range,
        }
    }
}

with!(Locations {
    with_origin(origin: some Range<usize>),
});

impl RenameParams {
    /// Rename the symbol at `offset` in `path` to `new_name`.
    pub fn new(
        tool: impl Into<String>,
        path: impl Into<String>,
        offset: usize,
        new_name: impl Into<String>,
    ) -> Self {
        Self {
            tool: tool.into(),
            path: path.into(),
            offset,
            new_name: new_name.into(),
        }
    }
}

impl FileEdit {
    /// `edits` of the file `path` as it is on disk.
    pub fn new(path: impl Into<String>, edits: Vec<Replacement>) -> Self {
        Self {
            path: path.into(),
            revision: None,
            edits,
        }
    }
}

with!(FileEdit {
    with_revision(revision: opt u64),
});

impl WorkspaceEdit {
    /// Edits across `files`.
    pub const fn new(files: Vec<FileEdit>) -> Self {
        Self { files }
    }
}
