mod validators;

use self::validators::{
    is_safe_cargo_args, is_safe_cd_args, is_safe_fd_args, is_safe_find_args, is_safe_git_args,
    is_safe_go_args, is_safe_js_pkg_args, is_safe_js_test_args, is_safe_printf_args,
    is_safe_pytest_args, is_safe_rg_args, is_safe_sort_args, is_safe_tree_args, is_safe_uniq_args,
};

/// Validates a shell command against the `Auto` mode allowlist.
pub(super) fn is_safe_shell_command(command: &str) -> bool {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return false;
    }

    // Reject control characters (including newlines), redirections, pipes, semicolons, and
    // command/variable substitution before splitting or tokenizing.
    if trimmed.bytes().any(|b| {
        (b < b' ' && b != b'\t') || b == 0x7f || matches!(b, b';' | b'|' | b'<' | b'>' | b'`')
    }) {
        return false;
    }
    if trimmed.contains("$(") || trimmed.contains("${") || trimmed.contains("$'") {
        return false;
    }

    let Some(segments) = split_safe_and_chains(trimmed) else {
        return false;
    };
    if segments.is_empty() {
        return false;
    }

    segments.into_iter().all(|segment| {
        tokenize_safe_segment(segment).is_some_and(|args| is_safe_single_command(&args))
    })
}

/// Splits a command on unquoted `&&` operators while rejecting single `&`, `&&&`, `&` inside
/// quotes, unclosed quotes, and empty chain segments.
fn split_safe_and_chains(command: &str) -> Option<Vec<&str>> {
    let bytes = command.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut quote: Option<u8> = None;

    while let Some(&b) = bytes.get(i) {
        if let Some(q) = quote {
            if b == q {
                quote = None;
            } else if b == b'&' || (q == b'"' && matches!(b, b'$' | b'\\')) {
                return None;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' | b'"' => {
                quote = Some(b);
                i += 1;
            }
            b'&' => {
                if bytes.get(i + 1) != Some(&b'&') || bytes.get(i + 2) == Some(&b'&') {
                    return None;
                }
                let segment = command.get(start..i)?.trim();
                if segment.is_empty() {
                    return None;
                }
                parts.push(segment);
                i += 2;
                start = i;
            }
            _ => i += 1,
        }
    }

    if quote.is_some() {
        return None;
    }
    let tail = command.get(start..)?.trim();
    if tail.is_empty() {
        return None;
    }
    parts.push(tail);
    Some(parts)
}

/// Tokenizes one simple shell command segment into unquoted arguments.
///
/// Rejects unclosed quotes, variable expansion, double-quoted escapes, and unquoted shell
/// metacharacters (`(`, `)`, `{`, `}`, `$`, `\`, `!`).
fn tokenize_safe_segment(segment: &str) -> Option<Vec<String>> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut has_token = false;
    let mut chars = segment.chars();

    while let Some(ch) = chars.next() {
        match ch {
            ' ' | '\t' => {
                if has_token {
                    tokens.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            '\'' => {
                has_token = true;
                let mut closed = false;
                for inner in chars.by_ref() {
                    if inner == '\'' {
                        closed = true;
                        break;
                    }
                    current.push(inner);
                }
                if !closed {
                    return None;
                }
            }
            '"' => {
                has_token = true;
                let mut closed = false;
                for inner in chars.by_ref() {
                    if inner == '"' {
                        closed = true;
                        break;
                    }
                    if matches!(inner, '$' | '\\' | '`') {
                        return None;
                    }
                    current.push(inner);
                }
                if !closed {
                    return None;
                }
            }
            '(' | ')' | '{' | '}' | '$' | '\\' | '!' => return None,
            other => {
                has_token = true;
                current.push(other);
            }
        }
    }

    if has_token {
        tokens.push(current);
    }
    (!tokens.is_empty()).then_some(tokens)
}

/// Resolves an allowlisted executable name, rejecting arbitrary directory paths such as
/// `/tmp/evil/ls`.
fn resolve_allowed_bin(first: &str) -> Option<&str> {
    if first.is_empty() {
        return None;
    }
    if matches!(first, "./scripts/check.sh" | "scripts/check.sh") {
        return Some("check.sh");
    }
    if !first.contains('/') && !first.contains('\\') {
        return Some(first);
    }
    for prefix in [
        "/bin/",
        "/usr/bin/",
        "/usr/local/bin/",
        "/opt/homebrew/bin/",
    ] {
        if let Some(name) = first.strip_prefix(prefix)
            && !name.is_empty()
            && !name.contains('/')
            && !name.contains('\\')
        {
            return Some(name);
        }
    }
    None
}

/// Checks a single parsed command against the binary allowlist and per-binary flag restrictions.
fn is_safe_single_command(tokens: &[String]) -> bool {
    let Some((first, args)) = tokens.split_first() else {
        return false;
    };
    let Some(bin) = resolve_allowed_bin(first) else {
        return false;
    };
    match bin {
        "ls" | "pwd" | "cat" | "head" | "tail" | "wc" | "grep" | "which" | "echo" | "stat"
        | "file" | "diff" | "check.sh" => true,
        "printf" => is_safe_printf_args(args),
        "cd" => is_safe_cd_args(args),
        "rg" => is_safe_rg_args(args),
        "find" => is_safe_find_args(args),
        "fd" => is_safe_fd_args(args),
        "tree" => is_safe_tree_args(args),
        "sort" => is_safe_sort_args(args),
        "uniq" => is_safe_uniq_args(args),
        "git" => is_safe_git_args(args),
        "cargo" => is_safe_cargo_args(args),
        "npm" | "pnpm" | "yarn" | "bun" => is_safe_js_pkg_args(args),
        "go" => is_safe_go_args(args),
        "pytest" => is_safe_pytest_args(args),
        "vitest" | "jest" => is_safe_js_test_args(args),
        _ => false,
    }
}

/// Returns `true` if `arg` equals `name` or starts with `{name}=`.
fn flag_matches(arg: &str, name: &str) -> bool {
    arg == name
        || arg
            .strip_prefix(name)
            .is_some_and(|rest| rest.starts_with('='))
}

/// Returns `true` if `arg` equals `-name`, `--name`, `-name=...`, or `--name=...`.
fn dash_flag_matches(arg: &str, name: &str) -> bool {
    let Some(rest) = arg.strip_prefix("--").or_else(|| arg.strip_prefix('-')) else {
        return false;
    };
    let flag_name = rest.split_once('=').map_or(rest, |(flag, _)| flag);
    flag_name == name
}

/// Returns `true` if a single-dash short option token contains `target` before any option in
/// `value_flags` that consumes the remainder of the token as its value.
fn short_flags_contain(arg: &str, target: char, value_flags: &str) -> bool {
    let Some(rest) = arg.strip_prefix('-') else {
        return false;
    };
    if rest.is_empty() || rest.starts_with('-') {
        return false;
    }
    for ch in rest.chars() {
        if ch == target {
            return true;
        }
        if value_flags.contains(ch) {
            break;
        }
    }
    false
}

/// Returns `true` if a path-like argument could escape the workspace (`/...`, `~...`, or `..`).
fn is_external_path_arg(arg: &str) -> bool {
    arg.starts_with('/') || arg.starts_with('~') || arg.starts_with('\\') || arg.contains("..")
}
