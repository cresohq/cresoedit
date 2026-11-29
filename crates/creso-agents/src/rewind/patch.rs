use std::io;

/// Reverses a single-file unified diff at its recorded line positions. Exact comparison
/// avoids fuzz and relocation into similar blocks written by a different turn.
pub(super) fn reverse(current: &str, diff: &str) -> io::Result<String> {
    let mut patch = diff.split_inclusive('\n').peekable();
    let mut source = current.split_inclusive('\n');
    let mut result = String::new();
    let mut position = 0usize;
    while let Some(header) = patch.next() {
        let (start, old_count, new_count) = parse_header(header).ok_or_else(invalid_patch)?;
        if start < position {
            return Err(invalid_patch());
        }
        for _ in position..start {
            result.push_str(source.next().ok_or_else(changed_file)?);
        }
        let mut old_left = old_count;
        let mut new_left = new_count;
        while old_left != 0 || new_left != 0 {
            let line = patch.next().ok_or_else(invalid_patch)?;
            let (marker, mut content) = line.split_at_checked(1).ok_or_else(invalid_patch)?;
            if patch
                .peek()
                .is_some_and(|line| line.starts_with("\\ No newline at end of file"))
            {
                patch.next();
                content = content.strip_suffix('\n').unwrap_or(content);
            }
            if matches!(marker, " " | "+") {
                new_left = new_left.checked_sub(1).ok_or_else(invalid_patch)?;
                if source.next() != Some(content) {
                    return Err(changed_file());
                }
            }
            if matches!(marker, " " | "-") {
                old_left = old_left.checked_sub(1).ok_or_else(invalid_patch)?;
                result.push_str(content);
            }
            if !matches!(marker, " " | "+" | "-") {
                return Err(invalid_patch());
            }
        }
        if new_count == 0 && (start != 0 || source.clone().next().is_some()) {
            return Err(changed_file());
        }
        position = start.checked_add(new_count).ok_or_else(invalid_patch)?;
    }
    if diff.is_empty() {
        return Err(invalid_patch());
    }
    result.extend(source);
    Ok(result)
}

fn parse_header(header: &str) -> Option<(usize, usize, usize)> {
    let mut spans = header.strip_prefix("@@ ")?.split_ascii_whitespace();
    let (_, old_count) = span(spans.next()?.strip_prefix('-')?)?;
    let (line, new_count) = span(spans.next()?.strip_prefix('+')?)?;
    if spans.next()? != "@@" || (old_count == 0 && new_count == 0) {
        return None;
    }
    let start = if new_count == 0 {
        line
    } else {
        line.checked_sub(1)?
    };
    Some((start, old_count, new_count))
}

fn span(span: &str) -> Option<(usize, usize)> {
    match span.split_once(',') {
        Some((line, count)) => Some((line.parse().ok()?, count.parse().ok()?)),
        None => Some((span.parse().ok()?, 1)),
    }
}

fn changed_file() -> io::Error {
    io::Error::other("File contents overlap with or moved since the agent edit")
}

fn invalid_patch() -> io::Error {
    io::Error::other("Agent edit record is incomplete or unsupported")
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    proptest! {
        #[test]
        fn reverse_keeps_text_outside_the_recorded_hunk(
            before in "[a-z]{1,20}",
            after in "[a-z]{1,20}",
            parallel in "[a-z]{1,20}",
        ) {
            let patch = format!("@@ -1,2 +1,2 @@\n-{before}\n+{after}\n context\n");
            let current = format!("{after}\ncontext\n{parallel}\n");
            let expected = format!("{before}\ncontext\n{parallel}\n");
            prop_assert_eq!(reverse(&current, &patch).ok(), Some(expected));
        }
    }

    #[test]
    fn reverses_multiple_hunks_including_a_missing_final_newline() -> io::Result<()> {
        let patch = "@@ -1,2 +1 @@\n-removed\n unchanged\n@@ -4 +3,2 @@\n-old\n+added\n+new\n\\ No newline at end of file\n";
        assert_eq!(
            reverse("unchanged\nintervening\nadded\nnew", patch)?,
            "removed\nunchanged\nintervening\nold\n"
        );
        assert!(reverse("shifted\nunchanged\nintervening\nadded\nnew", patch).is_err());
        Ok(())
    }

    #[test]
    fn cannot_reinsert_without_a_matching_anchor() -> io::Result<()> {
        let patch = "@@ -1 +0,0 @@\n-removed\n";
        assert_eq!(reverse("", patch)?, "removed\n");
        assert!(reverse("externally added\n", patch).is_err());
        assert!(reverse("text\n", "@@ -1 +1 @@\n").is_err());
        Ok(())
    }
}
