use creso_manager::{Work, WorkReport};

use super::*;

#[test]
fn every_problem_says_what_happened_to_which_chat_and_what_to_do() {
    let file = PathBuf::from("/chats/a.json");
    let cases = [
        (
            StoreProblem::SetAside {
                chat: Some("a".into()),
                kept: file.clone(),
            },
            ["Title of a", "A copy with its content was kept"],
        ),
        (
            StoreProblem::Newer {
                chat: Some("a".into()),
                file: file.clone(),
            },
            ["Title of a", "Update CresoEdit"],
        ),
        (
            StoreProblem::NotSaved {
                chat: "a".into(),
                error: StoreError::DiskFull,
            },
            [
                "Title of a",
                "the disk is full. CresoEdit keeps trying. Free some space",
            ],
        ),
        (
            StoreProblem::NotTakenOver(StoreError::Other("broken".into())),
            ["broken", "the next time it opens this project."],
        ),
        (
            StoreProblem::OldDamaged { file },
            ["What could be read is here", "unchanged"],
        ),
    ];
    for (problem, expected) in cases {
        let text = problem_text(&problem, |id| format!("Title of {id}"));
        for part in expected {
            assert!(text.contains(part), "{problem:?}: {text}");
        }
    }
}

#[test]
fn only_a_manager_that_does_not_run_is_worth_a_notice() {
    assert_eq!(manager_text(&ManagerState::Starting), None);
    assert_eq!(manager_text(&ManagerState::Running), None);
    let report = WorkReport {
        work: vec![Work::new("answer", "Fix the build")],
        total: 1,
    };
    let waiting = manager_text(&ManagerState::Waiting(report));
    assert!(waiting.is_some_and(|(text, again)| text.contains("Fix the build") && !again));
    let failed = ManagerState::Failed(LineEnd::UpdateThisProgram("9.0.0".into()));
    assert!(manager_text(&failed).is_some_and(|(text, again)| text.contains("9.0.0") && again));
}
