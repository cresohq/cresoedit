//! What the GitHub Stars badge says: label, tooltip, and the per-project key. No GPUI.

use std::path::Path;

use creso_github::stars::{GithubRepo, StarsDisplay};

/// The badge as the status bar draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StarsBadge {
    /// `★ 1.2k`, `★ …` while loading, `★ —` without a count.
    pub label: String,
    /// Repository and exact count, or why it is missing.
    pub tooltip: String,
}

impl StarsBadge {
    pub(crate) fn new(repo: &GithubRepo, display: StarsDisplay) -> Self {
        match display {
            StarsDisplay::Loading => Self {
                label: String::from("★ …"),
                tooltip: format!("{repo} on GitHub: loading the star count…"),
            },
            StarsDisplay::Count { stars, failure } => {
                let mut tooltip = format!("{repo} on GitHub: {}", exact_stars(stars));
                if let Some(failure) = failure {
                    tooltip.push_str("\nCould not refresh: ");
                    tooltip.push_str(failure.describe());
                }
                Self {
                    label: format!("★ {}", compact_count(stars)),
                    tooltip,
                }
            }
            StarsDisplay::Unavailable(failure) => Self {
                label: String::from("★ —"),
                tooltip: format!("{repo} on GitHub: {}", failure.describe()),
            },
        }
    }
}

/// `1 star`, `12,345 stars`.
fn exact_stars(stars: u64) -> String {
    let digits = stars.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    if stars == 1 {
        format!("{grouped} star")
    } else {
        format!("{grouped} stars")
    }
}

/// Short count for the bar: `999`, `1.2k`, `12k`, `1.5M` (rounded down, so it never overstates).
pub(crate) fn compact_count(stars: u64) -> String {
    let short = |value: u64, unit: u64, suffix: &str| {
        let whole = value / unit;
        let tenth = (value % unit) * 10 / unit;
        if whole < 10 && tenth > 0 {
            format!("{whole}.{tenth}{suffix}")
        } else {
            format!("{whole}{suffix}")
        }
    };
    match stars {
        0..1_000 => stars.to_string(),
        1_000..1_000_000 => short(stars, 1_000, "k"),
        _ => short(stars, 1_000_000, "M"),
    }
}

/// Key of a project folder in `github_stars_hidden`.
pub(crate) fn project_key(root: &Path) -> String {
    root.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use creso_github::stars::{GithubRepo, StarsDisplay, StarsFailure};

    use super::{StarsBadge, compact_count, exact_stars};

    #[test]
    fn compacts_counts_without_overstating() {
        let cases = [
            (0, "0"),
            (7, "7"),
            (999, "999"),
            (1_000, "1k"),
            (1_299, "1.2k"),
            (9_999, "9.9k"),
            (12_345, "12k"),
            (999_999, "999k"),
            (1_000_000, "1M"),
            (1_550_000, "1.5M"),
            (23_000_000, "23M"),
        ];
        for (stars, expected) in cases {
            assert_eq!(compact_count(stars), expected, "{stars}");
        }
    }

    #[test]
    fn groups_exact_counts() {
        assert_eq!(exact_stars(0), "0 stars");
        assert_eq!(exact_stars(1), "1 star");
        assert_eq!(exact_stars(1234), "1,234 stars");
        assert_eq!(exact_stars(1_234_567), "1,234,567 stars");
    }

    #[test]
    fn labels_each_state() {
        let repo = GithubRepo {
            owner: String::from("o"),
            name: String::from("r"),
        };
        let zero = StarsBadge::new(
            &repo,
            StarsDisplay::Count {
                stars: 0,
                failure: None,
            },
        );
        assert_eq!(zero.label, "★ 0");
        assert_eq!(zero.tooltip, "o/r on GitHub: 0 stars");
        let stale = StarsBadge::new(
            &repo,
            StarsDisplay::Count {
                stars: 5,
                failure: Some(StarsFailure::Offline),
            },
        );
        assert!(stale.tooltip.contains("Could not refresh"));
        let missing = StarsBadge::new(&repo, StarsDisplay::Unavailable(StarsFailure::MissingGh));
        assert_eq!(missing.label, "★ —");
        assert!(missing.tooltip.contains("not installed"));
        assert_eq!(StarsBadge::new(&repo, StarsDisplay::Loading).label, "★ …");
    }
}
