//! The report at the end of the agent's final message.

/// What the agent says happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportedResult {
    /// Implemented, pushed, and (in PR mode) PR opened.
    Done,
    /// Product question posted; issue labeled blocked.
    Blocked,
    /// Gave up.
    Failed,
}

/// Parsed report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentReport {
    /// `PILOT-RESULT`, if present.
    pub result: Option<ReportedResult>,
    /// `PILOT-CHECKS: passed`.
    pub checks_passed: bool,
    /// Markdown between the manual test markers.
    pub manual_test: Option<String>,
}

const OPEN_MARKER: &str = "<!-- manual-test -->";
const CLOSE_MARKER: &str = "<!-- /manual-test -->";

/// Reads `PILOT-RESULT`, `PILOT-CHECKS`, and the manual test block (last occurrence wins).
pub fn parse_agent_report(message: &str) -> AgentReport {
    let mut result = None;
    let mut checks_passed = false;
    for line in message.lines() {
        let line = line
            .trim()
            .trim_matches('`')
            .trim_start_matches(['-', '*', ' ']);
        if let Some(value) = strip_key(line, "PILOT-RESULT:") {
            result = match value.as_str() {
                "done" => Some(ReportedResult::Done),
                "blocked" => Some(ReportedResult::Blocked),
                "failed" => Some(ReportedResult::Failed),
                _ => result,
            };
        } else if let Some(value) = strip_key(line, "PILOT-CHECKS:") {
            checks_passed = value == "passed";
        }
    }
    let manual_test = message.rfind(OPEN_MARKER).and_then(|start| {
        let body_start = start + OPEN_MARKER.len();
        let rest = message.get(body_start..)?;
        let end = rest.find(CLOSE_MARKER)?;
        let body = rest.get(..end)?.trim();
        (!body.is_empty()).then(|| body.to_owned())
    });
    AgentReport {
        result,
        checks_passed,
        manual_test,
    }
}

fn strip_key(line: &str, key: &str) -> Option<String> {
    let head = line.get(..key.len())?;
    if !head.eq_ignore_ascii_case(key) {
        return None;
    }
    Some(
        line.get(key.len()..)
            .unwrap_or_default()
            .trim()
            .trim_matches(['*', '`', '.'])
            .to_ascii_lowercase(),
    )
}

#[cfg(test)]
mod tests {
    use super::{ReportedResult, parse_agent_report};

    #[test]
    fn parses_the_full_report() {
        let message = "All good.\n\n**PILOT-RESULT: done**\nPILOT-CHECKS: passed\n<!-- manual-test -->\n## #4 Title\n1. Open it\n<!-- /manual-test -->\n";
        let report = parse_agent_report(message);
        assert_eq!(report.result, Some(ReportedResult::Done));
        assert!(report.checks_passed);
        assert_eq!(
            report.manual_test.as_deref(),
            Some("## #4 Title\n1. Open it")
        );
    }

    #[test]
    fn verification_summary_stays_out_of_manual_tests() {
        let summary = "Verified opening and saving.\nPILOT-RESULT: done\nPILOT-CHECKS: passed";
        let report = parse_agent_report(summary);
        assert_eq!(report.result, Some(ReportedResult::Done));
        assert!(report.checks_passed);
        assert_eq!(report.manual_test, None);

        let remaining = "## #4 Typing\n1. Check IME input on real hardware.";
        let mixed = format!("{summary}\n<!-- manual-test -->\n{remaining}\n<!-- /manual-test -->");
        assert_eq!(
            parse_agent_report(&mixed).manual_test.as_deref(),
            Some(remaining)
        );
    }

    #[test]
    fn template_echo_is_not_a_result() {
        let report =
            parse_agent_report("PILOT-RESULT: done | blocked | failed\nPILOT-CHECKS: failed");
        assert_eq!(report.result, None);
        assert!(!report.checks_passed);
    }

    #[test]
    fn missing_report_and_unclosed_block() {
        let report = parse_agent_report("pilot-result: Blocked\n<!-- manual-test -->\nno end");
        assert_eq!(report.result, Some(ReportedResult::Blocked));
        assert_eq!(report.manual_test, None);
        assert_eq!(parse_agent_report("").result, None);
    }
}
