//! Extension changes an agent proposed and the user applied: run as one store change, with the
//! result of every step reported back.

use creso_agents::creso_mcp::setup::ExtensionAction;
use creso_extensions::addons::settings::SecretStore;
use creso_kit::{Context, Window};

use super::Change;
use crate::workspace::CresoWorkspace;

/// One extension step, keyed by the proposal row it came from.
pub(crate) struct AgentExtensionStep {
    pub(crate) row: usize,
    pub(crate) id: String,
    pub(crate) action: ExtensionAction,
}

/// The result of every step, in order.
pub(crate) type AgentExtensionResults = Vec<(usize, Result<(), String>)>;

/// Starts `steps` as one store change. The receiver gets the result of every step, or closes
/// when the change could not run. Returns an error at once while another change runs.
pub(crate) fn run_agent_extension_steps(
    ws: &mut CresoWorkspace,
    steps: Vec<AgentExtensionStep>,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) -> Result<async_channel::Receiver<AgentExtensionResults>, String> {
    if ws.extensions.addons.change != Change::Idle {
        return Err(String::from(tr!(
            "extensions.agent.another_extension_change_is_running"
        )));
    }
    let mut planned = Vec::with_capacity(steps.len());
    for step in steps {
        let release = match step.action {
            ExtensionAction::Install => match ws.extensions.addons.release(&step.id) {
                Some(release) if release.manifest.compatible() => Some(release.clone()),
                Some(_) => {
                    planned.push(Err((
                        step.row,
                        String::from(tr!("extensions.agent.no_version_of_it_runs_on")),
                    )));
                    continue;
                }
                None => {
                    planned.push(Err((
                        step.row,
                        String::from(tr!("extensions.agent.it_is_not_in_the_extension")),
                    )));
                    continue;
                }
            },
            _ => None,
        };
        planned.push(Ok((step, release)));
    }
    let catalog = ws.extensions.addons.catalog.clone();
    let secrets = SecretStore::for_user();
    let (sender, receiver) = async_channel::bounded(1);
    ws.change_addons(window, cx, move |store| {
        let mut results = Vec::with_capacity(planned.len());
        for step in planned {
            let (step, release) = match step {
                Ok(step) => step,
                Err((row, error)) => {
                    results.push((row, Err(error)));
                    continue;
                }
            };
            let result = match (step.action, release, catalog.as_ref()) {
                (ExtensionAction::Install, Some(release), Some(catalog)) => {
                    store.install(catalog, &release)
                }
                (ExtensionAction::Install, _, _) => {
                    results.push((
                        step.row,
                        Err(String::from(tr!(
                            "extensions.agent.the_catalog_is_not_loaded"
                        ))),
                    ));
                    continue;
                }
                (ExtensionAction::Uninstall, _, _) => store.remove(&step.id).and_then(|()| {
                    secrets
                        .as_ref()
                        .map_or(Ok(()), |secrets| secrets.remove_extension(&step.id))
                        .map_err(Into::into)
                }),
                (ExtensionAction::Enable, _, _) => store.set_enabled(&step.id, true),
                (ExtensionAction::Disable, _, _) => store.set_enabled(&step.id, false),
            };
            results.push((step.row, result.map_err(|error| error.to_string())));
        }
        let _ = sender.try_send(results);
        Ok(())
    });
    Ok(receiver)
}
