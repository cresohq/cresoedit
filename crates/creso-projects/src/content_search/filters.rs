use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

/// Invalid glob in one of the project search fields.
#[derive(Debug, thiserror::Error)]
pub enum SearchPathFilterError {
    #[error("Files to include: {0}")]
    Include(#[source] globset::Error),
    #[error("Files to exclude: {0}")]
    Exclude(#[source] globset::Error),
}

/// File selection for project-wide text search.
#[derive(Debug, Clone, Copy)]
pub struct SearchFileFilters<'a> {
    pub include: &'a str,
    pub exclude: &'a str,
    pub respect_gitignore: bool,
}

impl Default for SearchFileFilters<'_> {
    fn default() -> Self {
        Self {
            include: "",
            exclude: "",
            respect_gitignore: true,
        }
    }
}

pub(super) fn compile_patterns(input: &str) -> Result<GlobSet, globset::Error> {
    let mut builder = GlobSetBuilder::new();
    let mut brace_depth = 0usize;
    let mut in_class = false;
    let mut escaped = false;
    let patterns = input.split(|character| {
        if escaped {
            escaped = false;
            return false;
        }
        match character {
            '\\' => escaped = true,
            '[' => in_class = true,
            ']' => in_class = false,
            '{' if !in_class => brace_depth += 1,
            '}' if !in_class => brace_depth = brace_depth.saturating_sub(1),
            ',' => return !in_class && brace_depth == 0,
            _ => {}
        }
        false
    });

    for pattern in patterns
        .map(str::trim)
        .filter(|pattern| !pattern.is_empty())
    {
        let pattern = strip_result_line_number(pattern);
        let glob = match pattern.trim_end_matches('/') {
            "." | "**" => "**".to_owned(),
            extension if extension == pattern && is_extension_shorthand(extension) => {
                format!("**/*{extension}")
            }
            pattern if pattern.starts_with("**/") => pattern.to_owned(),
            pattern => pattern
                .strip_prefix("./")
                .map_or_else(|| format!("**/{pattern}"), str::to_owned),
        };
        builder.add(
            GlobBuilder::new(&glob)
                .literal_separator(true)
                .backslash_escape(true)
                .case_insensitive(cfg!(any(target_os = "macos", windows)))
                .build()?,
        );
    }
    builder.build()
}

fn is_extension_shorthand(pattern: &str) -> bool {
    pattern.strip_prefix('.').is_some_and(|extension| {
        extension.split('.').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|character| character.is_alphanumeric() || matches!(character, '_' | '-'))
        })
    })
}

fn strip_result_line_number(pattern: &str) -> &str {
    if let Some((path, line)) = pattern.rsplit_once(':')
        && !path.is_empty()
        && !path.contains(['*', '?', '[', '{', '\\'])
        && !line.is_empty()
        && line.bytes().all(|byte| byte.is_ascii_digit())
    {
        return path;
    }
    pattern
}
