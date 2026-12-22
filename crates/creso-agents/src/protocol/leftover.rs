//! Process groups of closed sessions, so quitting CresoEdit also stops the helpers their agents
//! left behind.
//!
//! Closing or parking a chat kills only its agent: helpers it started (language servers, a
//! worker process the next run of the same CLI reuses, a command left running in the background)
//! keep running in the agent's process group. Quitting stops them as well.
//!
//! The agent that led a remembered group is reaped, so its id could in theory name another
//! group by quit time: the id is only free again once every member of the group exited.
//! [`LeftoverGroups::kill_all`] therefore skips a group whose leader id belongs to a running
//! process again, and on Linux only kills members in CresoEdit's own session (agents and their
//! helpers stay in it; terminals, other apps, and detached services do not).

/// Process groups of closed sessions that may still hold helpers.
#[derive(Debug, Default)]
pub(crate) struct LeftoverGroups(Vec<u32>);

impl LeftoverGroups {
    /// Remembers `groups` and forgets every remembered group that has no process left.
    pub(crate) fn remember(&mut self, groups: impl IntoIterator<Item = u32>) {
        for group in groups {
            if !self.0.contains(&group) {
                self.0.push(group);
            }
        }
        self.0.retain(|&group| group_exists(group));
    }

    /// Kills the processes still in remembered groups, without waiting for them.
    pub(crate) fn kill_all(&mut self) {
        let groups: Vec<u32> = self
            .0
            .drain(..)
            // A running process with the leader's id means the id was handed out again.
            .filter(|&group| !sys::process_exists(group))
            .collect();
        if !groups.is_empty() {
            sys::kill_groups(&groups);
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) const fn len(&self) -> usize {
        self.0.len()
    }
}

/// Whether any process is still in the process group `group`.
#[cfg_attr(
    not(unix),
    expect(
        clippy::missing_const_for_fn,
        reason = "the Unix version asks the kernel"
    )
)]
pub(crate) fn group_exists(group: u32) -> bool {
    sys::group_exists(group)
}

/// Process group and session of a process, from the text of `/proc/<pid>/stat`.
///
/// The command name in parentheses may itself contain spaces and parentheses, so the fields
/// are counted from the last `)`.
#[cfg_attr(
    not(any(target_os = "linux", test)),
    expect(dead_code, reason = "only Linux has /proc")
)]
fn parse_stat_group_session(stat: &str) -> Option<(u32, u32)> {
    let (_, rest) = stat.rsplit_once(')')?;
    // state, ppid, pgrp, session
    let mut fields = rest.split_whitespace().skip(2);
    let group = fields.next()?.parse().ok()?;
    let session = fields.next()?.parse().ok()?;
    Some((group, session))
}

#[cfg(unix)]
mod sys {
    use rustix::process::{Pid, Signal, test_kill_process, test_kill_process_group};

    fn pid(id: u32) -> Option<Pid> {
        i32::try_from(id).ok().and_then(Pid::from_raw)
    }

    /// Whether any process is still in the process group `group`.
    pub(super) fn group_exists(group: u32) -> bool {
        pid(group).is_some_and(|pid| test_kill_process_group(pid).is_ok())
    }

    /// Whether a process with the id `id` exists.
    pub(super) fn process_exists(id: u32) -> bool {
        pid(id).is_some_and(|pid| test_kill_process(pid).is_ok())
    }

    /// Sends `SIGKILL` to the members of `groups` that are in this process's session.
    #[cfg(target_os = "linux")]
    pub(super) fn kill_groups(groups: &[u32]) {
        use rustix::process::{getsid, kill_process};

        let Ok(own_session) = getsid(None) else {
            return;
        };
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return;
        };
        for entry in entries.flatten() {
            let Some(member) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<u32>().ok())
                .and_then(pid)
            else {
                continue;
            };
            let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
                continue;
            };
            if let Some((group, session)) = super::parse_stat_group_session(&stat)
                && groups.contains(&group)
                && pid(session) == Some(own_session)
            {
                let _ = kill_process(member, Signal::KILL);
            }
        }
    }

    /// Sends `SIGKILL` to every process in `groups` (there is no `/proc` to check sessions).
    #[cfg(not(target_os = "linux"))]
    pub(super) fn kill_groups(groups: &[u32]) {
        use rustix::process::kill_process_group;

        for group in groups.iter().filter_map(|&group| pid(group)) {
            let _ = kill_process_group(group, Signal::KILL);
        }
    }
}

#[cfg(not(unix))]
mod sys {
    pub(super) const fn group_exists(_group: u32) -> bool {
        false
    }

    pub(super) const fn process_exists(_id: u32) -> bool {
        false
    }

    pub(super) const fn kill_groups(_groups: &[u32]) {}
}

#[cfg(test)]
mod tests;
