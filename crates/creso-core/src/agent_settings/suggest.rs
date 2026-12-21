//! Closest setting keys to a key an agent got wrong, so the error lets it retry.

/// Most keys a suggestion names.
const MAX_SUGGESTIONS: usize = 3;

/// Up to three of `candidates` closest to `key` (by edit distance, or one containing the
/// other), best first. Empty when none is close.
#[must_use]
pub(super) fn closest<'a>(
    key: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Vec<&'a str> {
    let key = key.to_ascii_lowercase();
    let limit = (key.chars().count() / 3).max(2);
    let mut scored: Vec<(usize, &str)> = candidates
        .into_iter()
        .filter_map(|candidate| {
            let distance = edit_distance(&key, candidate);
            let contains = key.len() >= 4
                && candidate.len() >= 4
                && (candidate.contains(&key) || key.contains(candidate));
            (distance <= limit || contains).then_some((distance, candidate))
        })
        .collect();
    scored.sort_unstable();
    scored.dedup_by(|a, b| a.1 == b.1);
    scored
        .into_iter()
        .take(MAX_SUGGESTIONS)
        .map(|(_, candidate)| candidate)
        .collect()
}

/// Levenshtein distance between `a` and `b` in characters.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0; b.len() + 1];
    for (i, ca) in a.chars().enumerate() {
        let mut row = current.iter_mut();
        if let Some(first) = row.next() {
            *first = i + 1;
        }
        let mut left = i + 1;
        for ((cb, slot), window) in b.iter().zip(row).zip(previous.windows(2)) {
            let (diagonal, up) = match window {
                [diagonal, up] => (*diagonal, *up),
                _ => (left, left),
            };
            let cost = usize::from(ca != *cb);
            left = (diagonal + cost).min(up + 1).min(left + 1);
            *slot = left;
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous.last().copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{closest, edit_distance};

    #[test]
    fn edit_distance_counts_single_character_edits() {
        assert_eq!(edit_distance("", ""), 0);
        assert_eq!(edit_distance("abc", ""), 3);
        assert_eq!(edit_distance("", "abc"), 3);
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("soft_wrap", "soft_wrap"), 0);
        assert_eq!(edit_distance("softwrap", "soft_wrap"), 1);
    }

    #[test]
    fn closest_names_near_and_containing_keys_best_first() {
        let keys = [
            "font_size",
            "agent_input_font_size",
            "soft_wrap",
            "tab_size",
        ];
        assert_eq!(closest("fontsize", keys), vec!["font_size"]);
        assert_eq!(closest("Soft_Wrap", keys), vec!["soft_wrap"]);
        assert_eq!(closest("font_size_px", keys), vec!["font_size"]);
        assert_eq!(closest("input_font", keys), vec!["agent_input_font_size"]);
        assert_eq!(closest("zzzzzzzz", keys), Vec::<&str>::new());
    }
}
