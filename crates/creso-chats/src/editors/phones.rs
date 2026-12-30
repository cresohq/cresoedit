//! What the editors know that the phones show, and which projects stay there without an editor.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use creso_chats_client::protocol::PhoneLook;
use creso_core::RemoteAccessConfig;
use creso_remote::{GitOverviewDto, PilotRunState, PilotStatusDto, RoutineDto};

use super::{Editors, ReadEditors};
use crate::clients::{ClientId, Clients};
use crate::context::{Host, ReadCx, Reads};
use crate::phone::Phone;

/// An editor that starts opens its projects within this time.
pub(super) const OPENS_WITHIN: Duration = Duration::from_secs(30);

/// The Pilots and the routines, by project.
pub(crate) type Views<'a> = (
    Vec<(&'a PathBuf, &'a Arc<PilotStatusDto>)>,
    Vec<(&'a PathBuf, &'a Arc<Vec<RoutineDto>>)>,
);

impl Editors {
    /// How the phones should look.
    pub(crate) fn phone_look(&self) -> Option<&PhoneLook> {
        Some(&self.current()?.look)
    }

    /// The Git state of the projects that windows show.
    pub(crate) fn phone_git(&self) -> BTreeMap<PathBuf, GitOverviewDto> {
        let shown = self.list.values().flat_map(|state| &state.git);
        shown
            .map(|(path, git)| (path.clone(), (**git).clone()))
            .collect()
    }

    /// The projects `cresocli remote` made reachable, while the Companion is on.
    pub(crate) fn told_for_phones(&self) -> BTreeSet<PathBuf> {
        let serves = self
            .current()
            .is_some_and(|state| state.settings.remote.enabled);
        if serves {
            self.told_for_phones.clone()
        } else {
            BTreeSet::new()
        }
    }

    /// The last editor left, or this program ends: phones go on seeing its projects.
    pub(super) fn keep_for_phones(&mut self, open: Vec<PathBuf>) {
        let serves = self
            .current()
            .is_some_and(|state| state.settings.remote.enabled);
        if !serves {
            self.for_phones.clear();
        } else if !open.is_empty() {
            self.for_phones = open.into_iter().collect();
        }
    }
}

/// What the phones show of a project, and what they do there, belongs to one editor.
pub(crate) trait PhoneViews: ReadEditors {
    /// The editor that speaks for `project`: the one whose Pilot works there, the one that shows
    /// it, or the newest one that knows it.
    fn phone_editor_of(&self, project: &Path) -> Option<ClientId> {
        let clients = Reads::<Clients>::try_state(self);
        let editors = self.editors()?.list.iter();
        let best = editors.max_by_key(|(id, state)| {
            let pilot = state.pilots.get(project);
            let works = pilot.is_some_and(|pilot| pilot.state != PilotRunState::Idle);
            let shows = clients.is_some_and(|clients| clients.shows(**id, project));
            let knows = pilot.is_some() || state.routines.contains_key(project);
            (works, shows, knows, **id)
        });
        best.map(|(id, _)| *id)
    }

    /// The Pilots and routines of the editors that are open.
    fn phone_views(&self) -> Views<'_> {
        let states = || self.editors().into_iter().flat_map(|e| &e.list);
        let speaks =
            |id: &ClientId, project: &Path| self.phone_editor_of(project).as_ref() == Some(id);
        let pilots = states().flat_map(|(id, state)| {
            let pilots = state.pilots.iter();
            pilots.filter(move |(project, _)| speaks(id, project))
        });
        let routines = states().flat_map(|(id, state)| {
            let routines = state.routines.iter();
            routines.filter(move |(project, _)| speaks(id, project))
        });
        (pilots.collect(), routines.collect())
    }
}

impl<T: ReadEditors + ?Sized> PhoneViews for T {}

impl dyn Host + '_ {
    /// The user turned the Companion on or off in a terminal, for `projects` as well. The
    /// settings of an open editor win; it follows the settings file by itself.
    pub(crate) fn follow_phones(&mut self, remote: RemoteAccessConfig, projects: Vec<PathBuf>) {
        let editors = self.editors_mut();
        if remote.enabled {
            editors.told_for_phones.extend(projects);
        } else {
            editors.told_for_phones.clear();
            editors.for_phones.clear();
        }
        let is_on = remote.enabled;
        if !editors.any() {
            editors.last.get_or_insert_default().settings.remote = remote;
        }
        self.pin_projects();
        Phone::follow_editors(self);
        if is_on {
            Phone::try_again(self);
        }
    }

    /// The manager before this one crashed while phones could reach `projects` because of
    /// `cresocli remote`. Without an editor, the settings the first terminal read decide.
    pub(crate) fn phones_after_crash(&mut self, projects: BTreeSet<PathBuf>) {
        if projects.is_empty() {
            return;
        }
        let editors = self.editors_mut();
        let told = editors.terminals.values().map(|told| &told.settings.remote);
        let on = |remote: &&RemoteAccessConfig| remote.enabled && remote.stay_reachable;
        let on = told.rev().find(on).cloned();
        if let Some(remote) = on.filter(|_| !editors.any()) {
            self.follow_phones(remote, projects.into_iter().collect());
        } else {
            editors.told_for_phones.extend(projects);
            self.pin_projects();
        }
    }
}

/// An editor is back: once it had time to open its projects, only those are there.
pub(super) fn editor_came(cx: &ReadCx<'_>) {
    if cx.global::<Editors>().for_phones.is_empty() {
        return;
    }
    let task = cx.spawn(async move |cx| {
        let background = cx.background_executor().clone();
        background.timer(OPENS_WITHIN).await;
        cx.update(|cx| {
            let editors = cx.global_mut::<Editors>();
            // Otherwise it left already, and the next one starts anew.
            if editors.any() {
                editors.for_phones.clear();
                cx.pin_projects();
            }
        });
    });
    task.detach();
}

#[cfg(test)]
mod tests;
