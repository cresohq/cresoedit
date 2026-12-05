//! The per-project manual test list (Markdown).
//!
//! Format: one `## [ ] #N Title` section per issue (`[x]` once tested), followed by its notes.
//! Anything before the first section is kept as-is.

use std::fmt::Write as _;

/// One section of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualTestEntry {
    /// Heading text without `## ` and the checkbox (e.g. `#12 Add dark mode`).
    pub heading: String,
    /// Issue number from the heading.
    pub issue: Option<u64>,
    /// Marked as tested.
    pub tested: bool,
    /// Notes below the heading (trimmed).
    pub body: String,
}

/// The whole list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ManualTestList {
    /// Text before the first section.
    pub preamble: String,
    /// Sections in file order.
    pub entries: Vec<ManualTestEntry>,
}

/// A change to the list, applied to the latest file contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManualTestOp {
    /// Mark entry `index` (if it still has `heading`) as tested or not.
    SetTested {
        /// Entry index.
        index: usize,
        /// Expected heading (guards against edits made in the editor meanwhile).
        heading: String,
        /// New state.
        tested: bool,
    },
    /// Remove entry `index` (if it still has `heading`).
    Remove {
        /// Entry index.
        index: usize,
        /// Expected heading.
        heading: String,
    },
    /// Append the agent's section.
    Append {
        /// Markdown section (`## #N Title` + notes).
        section: String,
        /// Heading used when the section has none.
        fallback_heading: String,
    },
}

const HEADER: &str =
    "# Manual tests\n\nWritten by Creso Pilot after each issue. Tick `[x]` once tested.\n";

impl ManualTestList {
    /// Parses the Markdown file.
    pub fn parse(text: &str) -> Self {
        let mut list = Self::default();
        let mut current: Option<(String, String)> = None;
        for line in text.lines() {
            if let Some(heading) = line.strip_prefix("## ") {
                if let Some((heading, body)) = current.take() {
                    list.entries.push(entry_from(&heading, &body));
                }
                current = Some((heading.to_owned(), String::new()));
            } else if let Some((_, body)) = current.as_mut() {
                body.push_str(line);
                body.push('\n');
            } else {
                list.preamble.push_str(line);
                list.preamble.push('\n');
            }
        }
        if let Some((heading, body)) = current {
            list.entries.push(entry_from(&heading, &body));
        }
        list
    }

    /// Renders the Markdown file.
    pub fn render(&self) -> String {
        let mut out = if self.preamble.trim().is_empty() {
            String::from(HEADER)
        } else {
            self.preamble.trim_end().to_owned() + "\n"
        };
        for entry in &self.entries {
            let mark = if entry.tested { "x" } else { " " };
            let _ = write!(out, "\n## [{mark}] {}\n", entry.heading);
            if !entry.body.is_empty() {
                out.push('\n');
                out.push_str(&entry.body);
                out.push('\n');
            }
        }
        out
    }

    /// Appends the agent's section (`## #N Title` + notes). Falls back to `fallback_heading`
    /// when the section has no heading.
    pub fn append_section(&mut self, section: &str, fallback_heading: &str) {
        let section = section.trim();
        let (heading, body) = section
            .strip_prefix("## ")
            .map_or((fallback_heading, section), |rest| {
                rest.split_once('\n').unwrap_or((rest, ""))
            });
        self.entries.push(entry_from(heading, body));
    }

    /// Marks entry `index` as tested or untested. Returns `false` for a stale index.
    pub fn set_tested(&mut self, index: usize, tested: bool) -> bool {
        self.entries
            .get_mut(index)
            .map(|entry| entry.tested = tested)
            .is_some()
    }

    /// Removes entry `index`. Returns `false` for a stale index.
    pub fn remove(&mut self, index: usize) -> bool {
        if index < self.entries.len() {
            self.entries.remove(index);
            true
        } else {
            false
        }
    }

    /// Applies `op`. Returns `false` when it no longer matches the list.
    pub fn apply(&mut self, op: &ManualTestOp) -> bool {
        let matches = |list: &Self, index: usize, heading: &str| {
            list.entries
                .get(index)
                .is_some_and(|entry| entry.heading == heading)
        };
        match op {
            ManualTestOp::SetTested {
                index,
                heading,
                tested,
            } => matches(self, *index, heading) && self.set_tested(*index, *tested),
            ManualTestOp::Remove { index, heading } => {
                matches(self, *index, heading) && self.remove(*index)
            }
            ManualTestOp::Append {
                section,
                fallback_heading,
            } => {
                self.append_section(section, fallback_heading);
                true
            }
        }
    }

    /// Number of entries not yet tested.
    pub fn open_count(&self) -> usize {
        self.entries.iter().filter(|entry| !entry.tested).count()
    }
}

fn entry_from(heading: &str, body: &str) -> ManualTestEntry {
    let heading = heading.trim();
    let checked = heading
        .strip_prefix("[x]")
        .or_else(|| heading.strip_prefix("[X]"));
    let (tested, rest) = checked.map_or_else(
        || (false, heading.strip_prefix("[ ]").unwrap_or(heading)),
        |rest| (true, rest),
    );
    let rest = rest.trim();
    let issue = rest.strip_prefix('#').and_then(|tail| {
        let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    });
    ManualTestEntry {
        heading: rest.to_owned(),
        issue,
        tested,
        body: body.trim().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::ManualTestList;

    #[test]
    fn round_trips_and_keeps_preamble() {
        let text = "# Mine\n\nnotes\n\n## [ ] #3 First\n\n1. Do it\n\n## [x] #4 Second\n";
        let list = ManualTestList::parse(text);
        assert_eq!(list.entries.len(), 2);
        assert_eq!(list.entries.first().and_then(|e| e.issue), Some(3));
        assert!(list.entries.get(1).is_some_and(|e| e.tested));
        assert_eq!(ManualTestList::parse(&list.render()), list);
        assert!(list.render().starts_with("# Mine\n\nnotes\n"));
    }

    #[test]
    fn ops_check_the_heading_first() {
        let mut list = ManualTestList::parse("## [ ] #1 One\n## [ ] #2 Two\n");
        let stale = super::ManualTestOp::Remove {
            index: 0,
            heading: String::from("#2 Two"),
        };
        assert!(!list.apply(&stale));
        assert!(list.apply(&super::ManualTestOp::SetTested {
            index: 1,
            heading: String::from("#2 Two"),
            tested: true,
        }));
        assert_eq!(list.open_count(), 1);
    }

    #[test]
    fn append_mark_and_remove() {
        let mut list = ManualTestList::default();
        list.append_section(
            "## #9 Dark mode\n**What changed:** x\n1. Open settings",
            "#9",
        );
        list.append_section("1. no heading", "#10 Fallback");
        assert_eq!(list.open_count(), 2);
        assert!(list.set_tested(0, true));
        assert!(!list.set_tested(5, true));
        assert_eq!(list.open_count(), 1);
        let rendered = list.render();
        assert!(
            rendered.contains("## [x] #9 Dark mode\n\n**What changed:** x\n1. Open settings\n")
        );
        assert!(rendered.contains("## [ ] #10 Fallback\n\n1. no heading\n"));
        assert!(list.remove(0));
        assert!(!list.remove(3));
        assert_eq!(list.entries.first().and_then(|e| e.issue), Some(10));
    }
}
