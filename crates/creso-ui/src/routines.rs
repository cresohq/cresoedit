//! Workspace wiring for Routines.

use creso_kit::App;

pub(crate) use creso_ui_pilot::routines::RoutinesHub;

pub(crate) fn twelve_hour(cx: &App) -> bool {
    cx.try_global::<crate::app_state::AppState>()
        .is_some_and(|state| crate::clock_format::is_12_hour(state.config.clock_format))
}

pub(crate) mod remote {
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::sync::Arc;

    use creso_kit::App;
    use creso_remote::RoutineDto;
    use creso_ui_pilot::routines::remote;

    pub(crate) use remote::RoutinesSent;

    pub(crate) fn needs_sync(sent: &RoutinesSent, cx: &App) -> bool {
        remote::needs_sync(sent, super::twelve_hour, cx)
    }

    pub(crate) fn sync(
        shown: &mut BTreeMap<PathBuf, Arc<Vec<RoutineDto>>>,
        sent: &mut RoutinesSent,
        cx: &App,
    ) {
        remote::sync(shown, sent, super::twelve_hour, cx);
    }
}
