//! What goes between two computers.

use std::path::Path;
use std::sync::Arc;

use creso_agents::{AgentProfilesConfig, ApprovalMode};
use creso_remote::RoutineDto;
use serde::{Deserialize, Serialize};

use super::{TestResult, check, kinds, names};
use crate::protocol::{
    AboutComputer, AwayProject, Batch, COMPUTER_PROTOCOL, Enters, FromComputer, SpokenVersion,
    ToComputer, ToLogic, Welcome,
};

pub(super) fn about() -> AboutComputer {
    let mut profiles = AgentProfilesConfig::default();
    profiles.set_approval_mode_for_workspace(Path::new("/work/example"), ApprovalMode::Auto);
    AboutComputer {
        name: "Workshop".into(),
        allow_approvals: true,
        planned_messages: true,
        delegation: creso_core::agent_delegation::AgentDelegationSettings::default(),
        editor_open: true,
        time_zone: Some("Europe/Berlin".into()),
        utc_offset_secs: 3600,
        profiles: Arc::new(profiles),
        projects: vec![AwayProject {
            path: "/work/example".into(),
            name: "example".into(),
            pilot: None,
            routines: Some(Arc::new(vec![RoutineDto {
                id: "routine-1".into(),
                name: "Triage".into(),
                schedule: "Every weekday at 08:00".into(),
                next_run_at: Some(1_800_000_000),
                paused: false,
                last_run: None,
                chat_ids: vec!["claude-1700000000-1".into()],
            }])),
        }],
    }
}

fn version() -> SpokenVersion {
    // The release of this program is no part of the protocol.
    SpokenVersion {
        protocol: COMPUTER_PROTOCOL,
        release: "4.7.0".into(),
    }
}

#[test]
fn messages_between_computers() -> TestResult {
    let from = [
        FromComputer::Enter(Enters {
            version: version(),
            session: "0f1e2d3c".into(),
            got: 3,
            unanswered: vec![7],
        }),
        FromComputer::Says {
            n: 7,
            says: ToLogic::Got(4),
        },
        FromComputer::Leaves,
    ];
    let kinds = kinds!(FromComputer: Enter Says Leaves);
    check("from_computer.json", &from, &names(&kinds))?;
    let to = [
        ToComputer::Welcome(Welcome {
            version: version(),
            heard: Some(8),
            done: vec![7],
        }),
        ToComputer::Changes(Batch {
            number: 1,
            first: true,
            ..Batch::default()
        }),
    ];
    let kinds = kinds!(ToComputer: Welcome Changes);
    check("to_computer.json", &to, &names(&kinds))
}

/// The number of the protocol and what the examples were with it.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    protocol: u32,
    examples: String,
}

/// FNV-1a, which is the same with every version of Rust.
fn fingerprint(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Two versions with the same number talk to each other, so every change needs another number.
/// After raising it, run this again with `CRESO_UPDATE_PROTOCOL=1`.
#[test]
fn a_changed_protocol_has_another_number() -> TestResult {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/protocol/examples");
    let mut all = String::new();
    for file in [
        "answers",
        "changes",
        "chat_actions",
        "chat_changes",
        "commands",
        "from_computer",
        "outcomes",
        "project_changes",
        "to_computer",
        "to_logic",
    ] {
        all += &std::fs::read_to_string(folder.join(file).with_extension("json"))?;
    }
    let now = Known {
        protocol: COMPUTER_PROTOCOL,
        // Without the number itself, and with the line ends of every system.
        examples: format!("{:016x}", fingerprint(&all.replace('\r', ""))),
    };
    let path = folder.join("computer_protocol.json");
    let known = std::fs::read_to_string(&path).ok();
    let known: Option<Known> = known.as_deref().map(serde_json::from_str).transpose()?;
    let raised = known.as_ref().is_none_or(|k| k.protocol != now.protocol);
    if raised && std::env::var_os("CRESO_UPDATE_PROTOCOL").is_some() {
        std::fs::write(&path, serde_json::to_string_pretty(&now)? + "\n")?;
        return Ok(());
    }
    assert_eq!(
        known.as_ref(),
        Some(&now),
        "the messages changed: raise COMPUTER_PROTOCOL and write the examples again"
    );
    Ok(())
}
