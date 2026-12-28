//! `.env` import: parses `KEY=value` lines into variables without running or expanding anything.
//!
//! Supported: blank lines, `#` comments, an optional `export ` prefix, unquoted values (a ` #`
//! starts a comment), single-quoted values (literal), and double-quoted values with `\n`, `\r`,
//! `\t`, `\"` and `\\` escapes. Quoted values may span lines. `$VAR`, `${VAR}`, `$(…)` and
//! backticks are kept as literal text. A key defined twice keeps its last value.

use creso_core::child_env::is_valid_name;

use super::model::{EnvVar, looks_secret};

/// A line that was skipped during import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DotEnvIssue {
    /// 1-based line number.
    pub line: usize,
    /// Why the line was skipped.
    pub reason: String,
}

/// Result of parsing a `.env` file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DotEnvImport {
    /// Variables in file order; credential-like names are marked secret.
    pub vars: Vec<EnvVar>,
    /// Lines that could not be read.
    pub issues: Vec<DotEnvIssue>,
}

/// Parses the text of a `.env` file.
pub fn parse_dotenv(text: &str) -> DotEnvImport {
    let mut import = DotEnvImport::default();
    let lines: Vec<&str> = text.lines().collect();
    let mut index = 0;
    while let Some(raw) = lines.get(index) {
        let line_no = index + 1;
        index += 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").map_or(line, str::trim_start);
        let Some((key, rest)) = line.split_once('=') else {
            import.issues.push(DotEnvIssue {
                line: line_no,
                reason: "expected KEY=value".to_owned(),
            });
            continue;
        };
        let key = key.trim();
        if !is_valid_name(key) {
            import.issues.push(DotEnvIssue {
                line: line_no,
                reason: format!("\"{key}\" is not a valid variable name"),
            });
            continue;
        }
        let value = match parse_value(rest.trim_start(), &lines, &mut index) {
            Ok(value) => value,
            Err(reason) => {
                import.issues.push(DotEnvIssue {
                    line: line_no,
                    reason,
                });
                continue;
            }
        };
        if value.contains('\0') {
            import.issues.push(DotEnvIssue {
                line: line_no,
                reason: "the value contains a NUL character".to_owned(),
            });
            continue;
        }
        let var = EnvVar {
            key: key.to_owned(),
            value,
            secret: looks_secret(key),
        };
        match import
            .vars
            .iter_mut()
            .find(|existing| existing.key == var.key)
        {
            Some(existing) => *existing = var,
            None => import.vars.push(var),
        }
    }
    import
}

/// Parses the value after `=`. Quoted values may continue on the following lines; `next` is
/// advanced past the lines they use.
fn parse_value(first: &str, lines: &[&str], next: &mut usize) -> Result<String, String> {
    let Some(quote) = first.chars().next().filter(|c| *c == '"' || *c == '\'') else {
        return Ok(strip_inline_comment(first).trim_end().to_owned());
    };
    let mut text = first.get(1..).unwrap_or_default().to_owned();
    let start = *next;
    loop {
        if let Some((value, after)) = take_quoted(&text, quote) {
            let after = after.trim_start();
            if !after.is_empty() && !after.starts_with('#') {
                return Err("unexpected text after the closing quote".to_owned());
            }
            return Ok(value);
        }
        let Some(line) = lines.get(*next) else {
            // Keep reading the following lines as their own entries.
            *next = start;
            return Err("missing closing quote".to_owned());
        };
        *next += 1;
        text.push('\n');
        text.push_str(line);
    }
}

/// Reads up to the closing `quote` in `text`; returns the value and the rest after the quote.
fn take_quoted(text: &str, quote: char) -> Option<(String, &str)> {
    let mut value = String::new();
    let mut chars = text.char_indices();
    while let Some((pos, c)) = chars.next() {
        if c == quote {
            return Some((value, text.get(pos + c.len_utf8()..).unwrap_or_default()));
        }
        if c == '\\' && quote == '"' {
            match chars.next() {
                Some((_, 'n')) => value.push('\n'),
                Some((_, 'r')) => value.push('\r'),
                Some((_, 't')) => value.push('\t'),
                Some((_, escaped @ ('"' | '\\'))) => value.push(escaped),
                Some((_, other)) => {
                    value.push('\\');
                    value.push(other);
                }
                None => value.push('\\'),
            }
            continue;
        }
        value.push(c);
    }
    None
}

/// Cuts an unquoted value at a `#` that follows whitespace (`a=b # note` → `b `).
fn strip_inline_comment(value: &str) -> &str {
    let mut previous_space = false;
    for (pos, c) in value.char_indices() {
        if c == '#' && previous_space {
            return value.get(..pos).unwrap_or(value);
        }
        previous_space = c.is_whitespace();
    }
    value
}

/// Suggested environment name for an imported file: `.env.staging` and `staging.env` give
/// `Staging`, a plain `.env` gives `Imported`.
pub fn import_name_for(file_name: &str) -> String {
    let stem = file_name
        .strip_prefix(".env.")
        .or_else(|| file_name.strip_suffix(".env"))
        .unwrap_or(file_name)
        .trim_matches(|c: char| c == '.' || c.is_whitespace());
    if stem.is_empty() || stem == ".env" || file_name == ".env" {
        return "Imported".to_owned();
    }
    let mut chars = stem.chars();
    chars.next().map_or_else(
        || "Imported".to_owned(),
        |first| first.to_uppercase().chain(chars).collect(),
    )
}

#[cfg(test)]
mod tests;
