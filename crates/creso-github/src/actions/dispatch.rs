//! Manual dispatch: whether a workflow has a `workflow_dispatch` trigger, its inputs, and the
//! validated request.
//!
//! Workflows are read with a small indentation-based reader for the parts of YAML that the
//! `on:` block uses (block mappings, block and flow sequences, quoted scalars). A workflow it
//! cannot read as dispatchable is not offered; GitHub stays the final judge when it is run.

#[cfg(test)]
mod tests;

/// Type of a `workflow_dispatch` input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputKind {
    String,
    Boolean,
    Number,
    Environment,
    /// One of the listed options.
    Choice(Vec<String>),
}

/// One `workflow_dispatch` input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowInput {
    pub name: String,
    pub description: String,
    pub required: bool,
    pub default: String,
    pub kind: InputKind,
}

/// A validated dispatch: workflow, ref, and the inputs to pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchRequest {
    pub workflow_id: u64,
    pub git_ref: String,
    /// `(name, value)` for every non-empty input.
    pub inputs: Vec<(String, String)>,
}

impl DispatchRequest {
    /// Checks the ref and `values` (one per input, in order) against `inputs`.
    ///
    /// # Errors
    ///
    /// Returns a message for the first problem: an empty or invalid ref, a missing required
    /// input, or a value that does not fit the input's type.
    pub fn build(
        workflow_id: u64,
        git_ref: &str,
        inputs: &[WorkflowInput],
        values: &[String],
    ) -> Result<Self, String> {
        let git_ref = git_ref.trim();
        if git_ref.is_empty() {
            return Err(String::from(
                "Enter the branch or tag to run the workflow on.",
            ));
        }
        if git_ref.chars().any(char::is_whitespace) || git_ref.starts_with('-') {
            return Err(format!("`{git_ref}` is not a valid branch or tag name."));
        }
        let mut pairs = Vec::new();
        for (index, input) in inputs.iter().enumerate() {
            let value = values.get(index).map_or("", |value| value.trim());
            if !valid_input_name(&input.name) {
                return Err(format!("The input name `{}` is not supported.", input.name));
            }
            if value.is_empty() {
                if input.required {
                    return Err(format!("Fill in the required input `{}`.", input.name));
                }
                continue;
            }
            check_value(input, value)?;
            pairs.push((input.name.clone(), value.to_owned()));
        }
        Ok(Self {
            workflow_id,
            git_ref: git_ref.to_owned(),
            inputs: pairs,
        })
    }
}

fn valid_input_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
}

fn check_value(input: &WorkflowInput, value: &str) -> Result<(), String> {
    match &input.kind {
        InputKind::Boolean if value != "true" && value != "false" => {
            Err(format!("The input `{}` must be true or false.", input.name))
        }
        InputKind::Number if value.parse::<f64>().is_err() => {
            Err(format!("The input `{}` must be a number.", input.name))
        }
        InputKind::Choice(options) if !options.iter().any(|option| option == value) => Err(
            format!("Pick one of the options for the input `{}`.", input.name),
        ),
        _ => Ok(()),
    }
}

/// One non-empty YAML line without its comment.
#[derive(Debug)]
struct Line<'a> {
    indent: usize,
    text: &'a str,
}

/// Returns the inputs when `yaml` has a `workflow_dispatch` trigger, `None` otherwise.
pub fn parse_dispatch_inputs(yaml: &str) -> Option<Vec<WorkflowInput>> {
    let lines: Vec<Line<'_>> = yaml.lines().filter_map(to_line).collect();
    let on = lines.iter().position(|line| {
        line.indent == 0
            && key_value(line.text).is_some_and(|(key, _)| matches!(key, "on" | "true"))
    })?;
    let (_, value) = key_value(lines.get(on)?.text)?;
    if !value.is_empty() {
        return flow_items(value)
            .iter()
            .any(|item| item == "workflow_dispatch")
            .then(Vec::new);
    }
    if sequence_items(&lines, on)
        .iter()
        .any(|item| item == "workflow_dispatch")
    {
        return Some(Vec::new());
    }
    let dispatch = child_with_key(&lines, on, "workflow_dispatch")?;
    let Some(inputs) = child_with_key(&lines, dispatch, "inputs") else {
        return Some(Vec::new());
    };
    Some(
        children(&lines, inputs)
            .into_iter()
            .filter_map(|index| parse_input(&lines, index))
            .collect(),
    )
}

fn parse_input(lines: &[Line<'_>], index: usize) -> Option<WorkflowInput> {
    let (name, _) = key_value(lines.get(index)?.text)?;
    let mut input = WorkflowInput {
        name: unquote(name),
        description: String::new(),
        required: false,
        default: String::new(),
        kind: InputKind::String,
    };
    let mut options = Vec::new();
    let mut kind = String::from("string");
    for child in children(lines, index) {
        let Some((key, value)) = lines.get(child).and_then(|line| key_value(line.text)) else {
            continue;
        };
        match key {
            "description" => input.description = block_or_scalar(lines, child, value),
            "required" => input.required = unquote(value) == "true",
            "default" => input.default = unquote(value),
            "type" => kind = unquote(value).to_ascii_lowercase(),
            "options" if value.is_empty() => options = sequence_items(lines, child),
            "options" => options = flow_items(value),
            _ => {}
        }
    }
    input.kind = match kind.as_str() {
        "boolean" => InputKind::Boolean,
        "number" => InputKind::Number,
        "environment" => InputKind::Environment,
        "choice" => InputKind::Choice(options),
        _ => InputKind::String,
    };
    Some(input)
}

fn to_line(raw: &str) -> Option<Line<'_>> {
    let text = strip_comment(raw).trim_end();
    let trimmed = text.trim_start();
    if trimmed.is_empty() || trimmed == "---" {
        return None;
    }
    Some(Line {
        indent: text.len() - trimmed.len(),
        text: trimmed,
    })
}

/// Cuts a `#` comment that starts the line or follows a space, outside quotes.
fn strip_comment(line: &str) -> &str {
    find_unquoted(line, |_, ch, previous| {
        ch == '#' && previous.is_whitespace()
    })
    .and_then(|index| line.get(..index))
    .unwrap_or(line)
}

/// Splits `key: value` (the value may be empty). Sequence items (`- …`) are not mappings.
fn key_value(text: &str) -> Option<(&str, &str)> {
    if text.starts_with("- ") || text == "-" {
        return None;
    }
    let colon = find_unquoted(text, |index, ch, _| {
        ch == ':'
            && text
                .get(index + 1..)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
    })?;
    let key = text.get(..colon)?.trim();
    let value = text.get(colon + 1..)?.trim();
    Some((key.trim_matches(|c| c == '"' || c == '\''), value))
}

/// Byte index of the first character outside quoted scalars that `matches` accepts (called
/// with the index, the character, and the character before it).
///
/// A quote opens a quoted scalar only where a scalar starts (line start, after `: `, `- `,
/// `[`, `{`, or `,`), so apostrophes inside plain values (`don't`) stay text. Inside quotes,
/// `\"` and `''` are escapes.
fn find_unquoted(text: &str, mut matches: impl FnMut(usize, char, char) -> bool) -> Option<usize> {
    let mut quote: Option<char> = None;
    let mut previous = ' ';
    let mut last_token: Option<char> = None;
    let mut chars = text.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        match quote {
            Some('"') if ch == '\\' => {
                chars.next();
            }
            Some(open) if ch == open => {
                if open == '\'' && chars.peek().is_some_and(|&(_, next)| next == '\'') {
                    chars.next();
                } else {
                    quote = None;
                    last_token = Some(ch);
                }
            }
            Some(_) => {}
            None => {
                let scalar_start = last_token
                    .is_none_or(|c| matches!(c, ':' | '-' | '[' | '{' | ','))
                    && (previous.is_whitespace() || matches!(previous, '[' | '{' | ','));
                if matches!(ch, '\'' | '"') && scalar_start {
                    quote = Some(ch);
                } else if matches(index, ch, previous) {
                    return Some(index);
                }
                if !ch.is_whitespace() {
                    last_token = Some(ch);
                }
            }
        }
        previous = ch;
    }
    None
}

/// Indexes of the direct children of the line at `parent`.
fn children(lines: &[Line<'_>], parent: usize) -> Vec<usize> {
    let Some(parent_indent) = lines.get(parent).map(|line| line.indent) else {
        return Vec::new();
    };
    let mut child_indent = None;
    let mut out = Vec::new();
    for (index, line) in lines.iter().enumerate().skip(parent + 1) {
        if line.indent <= parent_indent {
            break;
        }
        let indent = *child_indent.get_or_insert(line.indent);
        if line.indent == indent {
            out.push(index);
        }
    }
    out
}

fn child_with_key(lines: &[Line<'_>], parent: usize, key: &str) -> Option<usize> {
    children(lines, parent).into_iter().find(|&index| {
        lines
            .get(index)
            .and_then(|line| key_value(line.text))
            .is_some_and(|(found, _)| found == key)
    })
}

/// Items of a block sequence under the line at `parent` (YAML also allows `- item` at the
/// parent's own indentation).
fn sequence_items(lines: &[Line<'_>], parent: usize) -> Vec<String> {
    let Some(parent_indent) = lines.get(parent).map(|line| line.indent) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    let mut item_indent: Option<usize> = None;
    for line in lines.iter().skip(parent + 1) {
        let indent = match item_indent {
            // Nested content of an item.
            Some(indent) if line.indent > indent => continue,
            Some(indent) => indent,
            None => line.indent,
        };
        let item = sequence_item(line.text);
        match item {
            Some(item) if line.indent == indent && line.indent >= parent_indent => {
                item_indent = Some(indent);
                items.push(unquote(item));
            }
            _ => break,
        }
    }
    items
}

fn sequence_item(text: &str) -> Option<&str> {
    text.strip_prefix("- ")
        .map(str::trim)
        .or_else(|| (text == "-").then_some(""))
}

/// Items of `[a, b]`, or the single scalar `a`.
fn flow_items(value: &str) -> Vec<String> {
    let value = value.trim();
    let inner = value
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .or_else(|| {
            value
                .strip_prefix('{')
                .and_then(|rest| rest.strip_suffix('}'))
        });
    inner.map_or_else(
        || vec![unquote(value)],
        |inner| {
            inner
                .split(',')
                .map(|item| unquote(item.split(':').next().unwrap_or(item).trim()))
                .filter(|item| !item.is_empty())
                .collect()
        },
    )
}

/// A scalar value, or the lines of a `|` / `>` block below `index` joined with spaces.
fn block_or_scalar(lines: &[Line<'_>], index: usize, value: &str) -> String {
    if !value.starts_with('|') && !value.starts_with('>') {
        return unquote(value);
    }
    let indent = lines.get(index).map_or(0, |line| line.indent);
    lines
        .iter()
        .skip(index + 1)
        .take_while(|line| line.indent > indent)
        .map(|line| line.text)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Removes surrounding quotes and decodes `''` (single) or `\"` and `\\` (double).
fn unquote(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 2 {
        if let Some(inner) = value
            .strip_prefix('\'')
            .and_then(|rest| rest.strip_suffix('\''))
        {
            return inner.replace("''", "'");
        }
        if let Some(inner) = value
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
        {
            return inner.replace("\\\"", "\"").replace("\\\\", "\\");
        }
    }
    value.to_owned()
}
