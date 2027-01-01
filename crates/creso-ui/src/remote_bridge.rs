//! This editor's part of the Remote Companion, which the chat manager serves: the settings of it,
//! and what the phones show of this editor and let it do.
//!
//! The looks, Creso Pilot, the routines, and the Git state go to the manager with everything else
//! it knows about this editor (`chats::about_changed`). They are only looked at while phones are
//! paired.

mod commands;
mod files;
mod host_theme;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use creso_chats_client::protocol::{EditorState, PhoneCommand, PhoneLook, PhonePairing};
use creso_core::RemoteAccessConfig;
use creso_kit::{App, BorrowAppContext, Global, Task, WeakEntity};
use creso_remote::{
    GitOverviewDto, PairedDeviceInfo, PilotStatusDto, QrMatrix, RemoteBridge, RemoteServerStatus,
    RoutineDto, SmartStatus, build_pairing_url, git_overview_from_summary,
};
use creso_ui_agents::chats;
use creso_ui_agents::phone::{self, Phones};

use crate::app_state::{notify_open_windows, open_windows};
use crate::keep_awake::KeepAwake;
use crate::workspace::CresoWorkspace;

pub(crate) use commands::for_phone;

/// Between two looks at what the phones show of this editor while one is connected.
const PAUSE: Duration = Duration::from_millis(500);
/// The same while phones are only paired.
const PAUSE_ALONE: Duration = Duration::from_secs(5);

/// The settings of the Remote Companion, and what the phones show of this editor.
/// What Settings → Remote shows that must not wait. Not when a device was last active, which
/// changes all the time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Shown {
    server: RemoteServerStatus,
    devices: Vec<String>,
    /// Whether there is a code, and whether it came with an invitation.
    pairing: Option<bool>,
    smart: Option<SmartStatus>,
}

#[derive(Default)]
pub(crate) struct RemoteService {
    shown: Shown,
    config: RemoteAccessConfig,
    look: PhoneLook,
    /// Last theme applied while the Companion was off.
    pending_theme: Option<String>,
    pilots: BTreeMap<PathBuf, Arc<PilotStatusDto>>,
    /// What the Creso Pilot overview last shown per project was built from.
    pilot_sent: HashMap<PathBuf, crate::pilot::remote::PilotSyncKey>,
    routines: BTreeMap<PathBuf, Arc<Vec<RoutineDto>>>,
    /// What the routines last shown per project were built from.
    routines_sent: crate::routines::remote::RoutinesSent,
    git: BTreeMap<PathBuf, Arc<GitOverviewDto>>,
    /// Looks at all that again and again. Present while phones are paired.
    follow: Option<Task<()>>,
    /// Counts down how long a pairing code is good for. Present while there is one.
    countdown: Option<Task<()>>,
    /// The chats as a Live call sees them. Made for the first one.
    live: Option<RemoteBridge>,
    live_tasks: Vec<Task<()>>,
    /// Counts the calls that were asked for: each one gets time to start.
    live_calls: u64,
}

impl Global for RemoteService {}

impl RemoteService {
    pub(crate) fn init(config: &RemoteAccessConfig, cx: &mut App) {
        cx.set_global(Self::default());
        cx.observe_global::<Phones>(Self::status_changed).detach();
        Self::apply_config(config, cx);
    }

    /// Applies the settings. The manager hears them with the other ones.
    pub(crate) fn apply_config(config: &RemoteAccessConfig, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let mut config = config.clone();
        config.sanitize();
        let before = &cx.global::<Self>().config;
        if *before == config {
            return;
        }
        let turned_on = config.enabled && !before.enabled;
        let service = cx.global_mut::<Self>();
        if let Some(live) = &service.live {
            live.set_allow_approvals(config.allow_approvals);
        }
        let smart = config.has_smart_connect();
        service.config = config;
        creso_ui_agents::away::allow_smart(creso_remote::SMART_CONNECT && smart, cx);
        if turned_on {
            if let Some(id) = cx.global_mut::<Self>().pending_theme.take() {
                Self::sync_host_theme(&id, cx);
            }
            Self::sync_themes(cx);
        }
        notify_open_windows(cx);
    }

    /// Adds what the manager has to know for the phones.
    pub(crate) fn fill(state: &mut EditorState, cx: &App) {
        let Some(service) = cx.try_global::<Self>() else {
            return;
        };
        state.settings.remote = service.config.clone();
        state.look = service.look.clone();
        state.pilots.clone_from(&service.pilots);
        state.routines.clone_from(&service.routines);
        state.git.clone_from(&service.git);
    }

    /// The server, the connected phones, the paired devices, or the pairing changed.
    fn status_changed(cx: &mut App) {
        let status = Phones::status(cx);
        let serving = status.is_serving();
        let paired = !status.devices.is_empty();
        let pairing = status.pairing.is_some();
        let devices = status.devices.iter().map(|device| device.id.clone());
        let shown = Shown {
            server: status.server.clone(),
            devices: devices.collect(),
            pairing: status
                .pairing
                .as_ref()
                .map(|code| code.invitation.is_some()),
            smart: status.smart.clone(),
        };
        KeepAwake::set_companion_paired(paired, cx);
        KeepAwake::set_companion_serving(serving, cx);
        let follows = serving && paired;
        // A phone that connects does not wait for the next look.
        let follow = follows.then(|| Self::follow(cx));
        let countdown = pairing.then(|| Self::count_down(cx));
        let service = cx.global_mut::<Self>();
        service.follow = follow;
        service.countdown = countdown;
        if !follows && service.forget_views() {
            chats::about_changed(cx);
        }
        if std::mem::replace(&mut cx.global_mut::<Self>().shown, shown.clone()) != shown {
            notify_open_windows(cx);
        }
    }

    fn forget_views(&mut self) -> bool {
        self.pilot_sent.clear();
        self.routines_sent.clear();
        let had = !(self.pilots.is_empty() && self.routines.is_empty() && self.git.is_empty());
        self.pilots.clear();
        self.routines.clear();
        self.git.clear();
        had
    }

    fn follow(cx: &App) -> Task<()> {
        cx.spawn(async move |cx| {
            loop {
                let pause = cx.update(|cx| {
                    Self::look(cx);
                    if Phones::status(cx).has_phones() {
                        PAUSE
                    } else {
                        PAUSE_ALONE
                    }
                });
                cx.background_executor().timer(pause).await;
            }
        })
    }

    /// Tells the manager what changed about Creso Pilot, the routines, and Git.
    fn look(cx: &mut App) {
        if Phones::status(cx).has_phones() {
            crate::pilot::remote::ensure_projects(cx);
        }
        let git = shown_git(cx);
        let service = cx.global::<Self>();
        let pilots = crate::pilot::remote::needs_sync(&service.pilot_sent, cx);
        let routines = crate::routines::remote::needs_sync(&service.routines_sent, cx);
        let git_changed = git.len() != service.git.len()
            || git
                .iter()
                .any(|(path, git)| service.git.get(path).is_none_or(|known| **known != *git));
        if !(pilots || routines || git_changed) {
            return;
        }
        cx.update_global::<Self, _>(|service, cx| {
            if pilots {
                let shown = &mut service.pilots;
                crate::pilot::remote::sync_pilots(shown, &mut service.pilot_sent, cx);
            }
            if routines {
                let shown = &mut service.routines;
                crate::routines::remote::sync(shown, &mut service.routines_sent, cx);
            }
            if git_changed {
                let git = git.into_iter();
                service.git = git.map(|(path, git)| (path, Arc::new(git))).collect();
            }
        });
        chats::about_changed(cx);
    }

    fn count_down(cx: &App) -> Task<()> {
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                cx.update(notify_open_windows);
            }
        })
    }

    /// Reads the paired devices also while the server never ran, for Settings → Remote.
    pub(crate) fn show(cx: &mut App) {
        phone::command(PhoneCommand::Look, cx, |_, _| {});
    }

    /// Starts the server again.
    pub(crate) fn restart(cx: &mut App) {
        phone::command(PhoneCommand::Restart, cx, |_, _| {});
    }

    /// Current runtime status of the remote server.
    pub(crate) fn status(cx: &App) -> RemoteServerStatus {
        Phones::status(cx).server.clone()
    }

    /// Lists paired devices for display in Settings.
    pub(crate) fn list_devices(cx: &App) -> &[PairedDeviceInfo] {
        &Phones::status(cx).devices
    }

    /// Asks for a new one-time code. `workspace` shows why there is none.
    pub(crate) fn start_pairing(workspace: WeakEntity<CresoWorkspace>, cx: &mut App) {
        phone::command(PhoneCommand::StartPairing, cx, move |answer, cx| {
            if let Err(error) = answer {
                // The window may be closed meanwhile.
                let _ = workspace.update(cx, |ws, cx| {
                    ws.set_error(error.text());
                    cx.notify();
                });
            }
        });
    }

    /// The code phones can pair with right now, with its address and QR code.
    pub(crate) fn active_pairing_display(cx: &App) -> Option<(PhonePairing, String, QrMatrix)> {
        let status = Phones::status(cx);
        let RemoteServerStatus::Running { access_url, .. } = &status.server else {
            return None;
        };
        let pairing = status.pairing.as_ref()?;
        if pairing.remaining_secs() == 0 {
            return None;
        }
        let pairing_url = build_pairing_url(access_url, &pairing.code);
        // The phone app reads both. An invitation also leads here from another network.
        let shown = pairing.invitation.as_deref().unwrap_or(&pairing_url);
        let qr = QrMatrix::encode(shown).ok()?;
        Some((pairing.clone(), pairing_url, qr))
    }

    /// Cancels any active pairing challenge.
    pub(crate) fn cancel_pairing(cx: &mut App) {
        phone::command(PhoneCommand::CancelPairing, cx, |_, _| {});
    }

    /// Revokes one paired device by ID.
    pub(crate) fn revoke_device(device_id: String, cx: &mut App) {
        phone::command(PhoneCommand::Revoke { device_id }, cx, |_, _| {});
    }

    /// Revokes all paired devices.
    pub(crate) fn revoke_all_devices(cx: &mut App) {
        phone::command(PhoneCommand::RevokeAll, cx, |_, _| {});
    }
}

/// The Git state of the projects that windows show.
fn shown_git(cx: &App) -> BTreeMap<PathBuf, GitOverviewDto> {
    let windows = open_windows(cx).into_iter();
    let git = windows.filter_map(|window| {
        let window = window.workspace.upgrade()?;
        let workspace = window.read(cx);
        let summary = git_overview_from_summary(workspace.git.summary.as_ref()?);
        Some((workspace.chat().bound_agent_cwd(cx), summary))
    });
    git.collect()
}
