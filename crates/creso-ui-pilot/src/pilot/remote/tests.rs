//! Companion sync of Pilot overviews.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use creso_agents::ProviderId;
use creso_github::GhStatus;
use creso_pilot::{PilotProvider, PilotSettings};
use creso_remote::{PilotStatusDto, RemoteBridge, workspace_id_for_path};
use gpui_kit::TestAppContext;

use super::{PilotSyncKey, needs_sync, sync_pilots};
use crate::pilot::PilotHub;
use creso_ui_shared::gh_status::SharedGhStatus;

const PROJECT: &str = "/tmp/creso-pilot-remote-sync-test";

fn sent(bridge: &RemoteBridge) -> Option<PilotStatusDto> {
    bridge.pilot_status(&workspace_id_for_path(Path::new(PROJECT)))
}

/// Settings loaded first, `gh` detected afterwards: the overview is sent again without the
/// "gh must be installed" blocker, although the Pilot itself did not change.
#[gpui_kit::test]
#[expect(clippy::expect_used, reason = "test setup")]
fn gh_detected_after_the_settings_sends_the_overview_again(cx: &TestAppContext) {
    let dir = tempfile::tempdir().expect("temp dir");
    let bridge = RemoteBridge::new(dir.path().join("devices.json"), true);
    let mut keys: HashMap<PathBuf, PilotSyncKey> = HashMap::new();

    cx.update(|cx| {
        let pilot = PilotHub::project(Path::new(PROJECT), cx);
        pilot.update(cx, |pilot, cx| {
            pilot.settings = Some(PilotSettings {
                providers: vec![PilotProvider {
                    provider: ProviderId::Claude,
                    profile_id: None,
                    model: None,
                    thinking: None,
                    priority: 0,
                }],
                full_auto_confirmed: true,
                ..PilotSettings::default()
            });
            pilot.changed(cx);
        });
        assert!(needs_sync(&keys, cx));
        sync_pilots(&bridge, &mut keys, cx);
        assert!(
            !needs_sync(&keys, cx),
            "an unchanged Pilot is not sent again"
        );
    });
    let before = sent(&bridge);
    assert_eq!(
        before.as_ref().and_then(|dto| dto.start_blocker.as_deref()),
        Some("The GitHub CLI (gh) must be installed and signed in.")
    );

    cx.update(|cx| {
        cx.set_global(SharedGhStatus {
            status: Some(GhStatus::Ready {
                binary: PathBuf::from("/usr/bin/gh"),
                version: None,
                account: None,
            }),
        });
        assert!(needs_sync(&keys, cx), "a gh change re-sends the overview");
        sync_pilots(&bridge, &mut keys, cx);
        assert!(!needs_sync(&keys, cx));
    });
    let after = sent(&bridge);
    assert_eq!(
        after.as_ref().and_then(|dto| dto.start_blocker.clone()),
        None
    );
    assert!(after.is_some_and(|dto| dto.can_start));
}
