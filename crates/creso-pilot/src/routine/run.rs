//! One run of a routine: which providers it tries, its chat title and branch, the prompt a
//! fallback provider gets, and how the run ended.

use creso_agents::ProviderId;

use super::RunResult;
use super::calendar::CivilDate;
use crate::fallback::FailureKind;
use crate::settings::PilotProvider;

/// Longest slug taken from the routine name for branch names.
const MAX_SLUG_CHARS: usize = 40;

/// Providers a run tries in order: the routine's own entry, then the project's Pilot list by
/// priority (list order within a priority).
///
/// This is the same fallback as Creso Pilot. An entry with the same provider and account as an
/// earlier one is left out: it would hit the same usage limit.
pub fn provider_order(own: &PilotProvider, pilot: &[PilotProvider]) -> Vec<PilotProvider> {
    let mut out = vec![own.clone()];
    let mut by_priority: Vec<&PilotProvider> = pilot.iter().collect();
    by_priority.sort_by_key(|entry| entry.priority);
    for entry in by_priority {
        let same_account = out
            .iter()
            .any(|e| e.provider == entry.provider && e.profile_id == entry.profile_id);
        if !same_account {
            out.push(entry.clone());
        }
    }
    out
}

/// Title of a run's chat: `Routine: <name> · <date>`.
pub fn chat_title(name: &str, date: CivilDate) -> String {
    format!("Routine: {} · {date}", name.trim())
}

/// Branch of a run in its own worktree: `routine/<slug-of-name>-<stamp>`, e.g.
/// `routine/triage-issues-20261213-0800`, so every run's commits stay on their own branch.
pub fn branch_name(name: &str, stamp: &str) -> String {
    let mut slug = String::new();
    for ch in name.chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
        if slug.len() >= MAX_SLUG_CHARS {
            break;
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        format!("routine/{stamp}")
    } else {
        format!("routine/{slug}-{stamp}")
    }
}

/// First prompt for the next provider after `previous` stopped with `kind`.
pub fn takeover_prompt(prompt: &str, previous: ProviderId, kind: FailureKind) -> String {
    format!(
        "{prompt}\n\n---\nNote: {} stopped before finishing this routine run ({}). Do the task \
         from the start; check first what is already done.",
        previous.display_name(),
        kind.label()
    )
}

/// How a run ended after no provider was left, given why each tried provider stopped.
///
/// When every provider stopped at its usage limit, the run is **skipped**; otherwise it failed
/// with the newest reason.
pub fn exhausted_outcome(failures: &[(ProviderId, FailureKind)]) -> (RunResult, String) {
    let all_limited = !failures.is_empty()
        && failures
            .iter()
            .all(|(_, kind)| *kind == FailureKind::UsageLimit);
    if all_limited {
        return (
            RunResult::Skipped,
            String::from("Every provider reached its usage limit"),
        );
    }
    let detail = failures.last().map_or_else(
        || String::from("No provider could start"),
        |(provider, kind)| format!("{}: {}", provider.display_name(), kind.label()),
    );
    (RunResult::Failed, detail)
}

#[cfg(test)]
mod tests {
    use creso_agents::ProviderId;

    use super::{branch_name, chat_title, exhausted_outcome, provider_order, takeover_prompt};
    use crate::fallback::FailureKind;
    use crate::routine::RunResult;
    use crate::routine::calendar::CivilDate;
    use crate::settings::PilotProvider;

    fn entry(provider: ProviderId, profile: Option<&str>, model: Option<&str>) -> PilotProvider {
        PilotProvider {
            profile_id: profile.map(ToOwned::to_owned),
            model: model.map(ToOwned::to_owned),
            ..PilotProvider::new(provider)
        }
    }

    #[test]
    fn the_routine_provider_comes_first_then_the_pilot_list() {
        let own = entry(ProviderId::Claude, None, Some("opus"));
        let pilot = [
            entry(ProviderId::Claude, None, Some("sonnet")),
            entry(ProviderId::Codex, None, None),
            entry(ProviderId::Claude, Some("work"), None),
        ];
        let order = provider_order(&own, &pilot);
        let providers: Vec<_> = order
            .iter()
            .map(|e| (e.provider, e.profile_id.as_deref()))
            .collect();
        assert_eq!(
            providers,
            [
                (ProviderId::Claude, None),
                (ProviderId::Codex, None),
                (ProviderId::Claude, Some("work")),
            ]
        );
        assert_eq!(order.first(), Some(&own));
        // The Pilot list is taken by priority, list order within a priority.
        let prioritized = [
            PilotProvider {
                priority: 1,
                ..entry(ProviderId::Codex, None, None)
            },
            entry(ProviderId::OpenCode, None, None),
        ];
        let first_fallback = provider_order(&own, &prioritized)
            .get(1)
            .map(|e| e.provider);
        assert_eq!(first_fallback, Some(ProviderId::OpenCode));
    }

    #[test]
    fn names_titles_and_branches() -> Result<(), String> {
        let date = CivilDate::new(2026, 12, 13).ok_or("date")?;
        assert_eq!(
            chat_title(" Triage issues ", date),
            "Routine: Triage issues · 2026-12-13"
        );
        assert_eq!(
            branch_name("Update *deps* — weekly!", "20261213-0800"),
            "routine/update-deps-weekly-20261213-0800"
        );
        assert_eq!(branch_name("???", "1"), "routine/1");
        Ok(())
    }

    #[test]
    fn takeover_names_the_previous_provider() {
        let text = takeover_prompt("Triage", ProviderId::Claude, FailureKind::UsageLimit);
        assert!(text.starts_with("Triage\n"));
        assert!(text.contains("usage limit reached"));
    }

    #[test]
    fn exhausted_runs_are_skipped_only_for_usage_limits() {
        let limited = [
            (ProviderId::Claude, FailureKind::UsageLimit),
            (ProviderId::Codex, FailureKind::UsageLimit),
        ];
        assert_eq!(exhausted_outcome(&limited).0, RunResult::Skipped);
        let mixed = [
            (ProviderId::Claude, FailureKind::UsageLimit),
            (ProviderId::Codex, FailureKind::Crashed),
        ];
        let (result, detail) = exhausted_outcome(&mixed);
        assert_eq!(result, RunResult::Failed);
        assert!(detail.contains("stopped unexpectedly"));
        assert_eq!(exhausted_outcome(&[]).0, RunResult::Failed);
    }
}
