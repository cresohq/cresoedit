//! Exact comparison of measured render counts against the checked-in baseline.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use super::Counts;

/// Render counts per scenario, as stored in `perf-baseline.json`.
pub(super) type Baseline = BTreeMap<String, Counts>;

/// Environment variable that makes scenarios record their counts instead of comparing them.
const UPDATE_ENV: &str = "CRESO_PERF_UPDATE";

/// One view whose render count differs from the baseline.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Deviation {
    pub(super) view: String,
    pub(super) expected: u64,
    pub(super) measured: u64,
}

impl Deviation {
    pub(super) const fn is_regression(&self) -> bool {
        self.measured > self.expected
    }
}

/// Lists every view whose count differs from `expected` (missing entries count as zero).
pub(super) fn compare(expected: &Counts, measured: &Counts) -> Vec<Deviation> {
    let mut views: Vec<&String> = expected.keys().chain(measured.keys()).collect();
    views.sort();
    views.dedup();
    views
        .into_iter()
        .filter_map(|view| {
            let expected = expected.get(view).copied().unwrap_or(0);
            let measured = measured.get(view).copied().unwrap_or(0);
            (expected != measured).then(|| Deviation {
                view: view.clone(),
                expected,
                measured,
            })
        })
        .collect()
}

/// Explains deviations for a failing scenario, regressions first.
pub(super) fn report(scenario: &str, deviations: &[Deviation]) -> String {
    let mut text = format!("Render counts for scenario `{scenario}` differ from the baseline:\n");
    for regression in [true, false] {
        for deviation in deviations
            .iter()
            .filter(|d| d.is_regression() == regression)
        {
            let label = if regression { "MORE" } else { "fewer" };
            let _ = writeln!(
                text,
                "  {label:>5}  {}: baseline {}, measured {}",
                deviation.view, deviation.expected, deviation.measured
            );
        }
    }
    if deviations.iter().any(Deviation::is_regression) {
        text.push_str(
            "More renders is a performance regression: find the extra notify or render-time \
             read (AGENTS.md §3.2). Raise the baseline only with a reason in the PR.\n",
        );
    } else {
        text.push_str("Fewer renders: lock in the gain with `./scripts/perf-check.sh --update`.\n");
    }
    text
}

/// File name of the checked-in baseline for this platform.
///
/// Linux and Windows have their own: the window's own title bar is one more view, and other font
/// metrics move what sits under the pointer of the scroll scenarios. Every other platform uses
/// the macOS counts.
const BASELINE_FILE: &str = if cfg!(target_os = "linux") {
    "perf-baseline-linux.json"
} else if cfg!(windows) {
    "perf-baseline-windows.json"
} else {
    "perf-baseline.json"
};

/// Location of the checked-in baseline.
pub(super) fn baseline_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(BASELINE_FILE)
}

/// Whether this run records new counts instead of comparing them.
pub(super) fn update_requested() -> bool {
    std::env::var_os(UPDATE_ENV).is_some()
}

/// Reads the baseline, treating a missing file as empty.
pub(super) fn load(path: &Path) -> Result<Baseline, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(|err| format!("{}: {err}", path.display())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Baseline::new()),
        Err(err) => Err(format!("{}: {err}", path.display())),
    }
}

/// Replaces one scenario's counts in the baseline file.
pub(super) fn store(path: &Path, scenario: &str, counts: &Counts) -> Result<(), String> {
    let mut baseline = load(path)?;
    baseline.insert(scenario.to_owned(), counts.clone());
    let mut text = serde_json::to_string_pretty(&baseline).map_err(|err| err.to_string())?;
    text.push('\n');
    std::fs::write(path, text).map_err(|err| format!("{}: {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(entries: &[(&str, u64)]) -> Counts {
        entries
            .iter()
            .map(|(name, count)| ((*name).to_owned(), *count))
            .collect()
    }

    #[test]
    fn equal_counts_have_no_deviations() {
        let expected = counts(&[("pane", 3), ("status_bar", 1)]);
        assert_eq!(compare(&expected, &expected.clone()), []);
    }

    #[test]
    fn new_views_and_dropped_views_both_deviate() {
        let expected = counts(&[("pane", 3), ("sidebar", 2)]);
        let measured = counts(&[("pane", 3), ("timeline_row", 4)]);
        assert_eq!(
            compare(&expected, &measured),
            [
                Deviation {
                    view: "sidebar".to_owned(),
                    expected: 2,
                    measured: 0
                },
                Deviation {
                    view: "timeline_row".to_owned(),
                    expected: 0,
                    measured: 4
                },
            ]
        );
    }

    #[test]
    fn report_lists_regressions_first_and_blocks_baseline_updates() {
        let deviations = compare(
            &counts(&[("a_fewer", 5), ("z_more", 1)]),
            &counts(&[("a_fewer", 4), ("z_more", 2)]),
        );
        let text = report("typing", &deviations);
        let more = text.find("z_more").unwrap_or(usize::MAX);
        let fewer = text.find("a_fewer").unwrap_or(0);
        assert!(more < fewer, "{text}");
        assert!(text.contains("performance regression"), "{text}");
    }

    #[test]
    fn report_for_improvements_asks_for_an_update() {
        let deviations = compare(&counts(&[("pane", 5)]), &counts(&[("pane", 4)]));
        assert!(report("typing", &deviations).contains("--update"));
    }

    #[test]
    fn store_replaces_only_the_given_scenario() -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(|err| err.to_string())?;
        let path = dir.path().join("baseline.json");
        store(&path, "typing", &counts(&[("pane", 3)]))?;
        store(&path, "scroll", &counts(&[("pane", 9)]))?;
        store(&path, "typing", &counts(&[("pane", 2)]))?;
        let baseline = load(&path)?;
        assert_eq!(baseline.get("typing"), Some(&counts(&[("pane", 2)])));
        assert_eq!(baseline.get("scroll"), Some(&counts(&[("pane", 9)])));
        Ok(())
    }
}
