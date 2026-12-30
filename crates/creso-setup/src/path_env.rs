//! Adding and removing one folder in the user's `PATH` value, leaving every other entry exactly
//! as it was (unexpanded `%VARIABLES%`, order, spelling).

#[cfg(test)]
mod tests;

/// Whether two `PATH` entries name the same folder (Windows paths ignore case and a trailing
/// backslash).
fn same_entry(a: &str, b: &str) -> bool {
    let trim = |entry: &str| entry.trim().trim_end_matches(['\\', '/']).to_lowercase();
    trim(a) == trim(b)
}

/// `path` with `entry` appended, or `None` when it is already there. Trailing separators stay
/// at the end, so [`remove_entry`] gives back exactly the original value.
pub(crate) fn add_entry(path: &str, entry: &str) -> Option<String> {
    if path.split(';').any(|existing| same_entry(existing, entry)) {
        return None;
    }
    let body = path.trim_end_matches(';');
    let trailing = path.get(body.len()..).unwrap_or_default();
    Some(if path.is_empty() {
        entry.to_owned()
    } else if body.is_empty() {
        // Only separators: keep every empty entry they make.
        format!("{path};{entry}")
    } else {
        format!("{body};{entry}{trailing}")
    })
}

/// `path` without `entry`, or `None` when it is not there.
pub(crate) fn remove_entry(path: &str, entry: &str) -> Option<String> {
    let kept: Vec<&str> = path
        .split(';')
        .filter(|existing| !same_entry(existing, entry))
        .collect();
    (kept.len() != path.split(';').count()).then(|| kept.join(";"))
}
