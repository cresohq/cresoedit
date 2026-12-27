//! The models a new chat can use.

use std::time::Duration;

use creso_agents::ProviderId;
use creso_remote::{ModelOptionDto, ProviderModelsDto, ProviderModelsReply, RemoteCommand};
use serde_json::{Value, json};

use super::{DESKTOP_WAIT, Outcome, Tools, choose_agent, wait_at_most};

/// Longest wait for the models before a chat starts, which needs the rest of the time itself.
const BEFORE_CHAT: Duration = Duration::from_secs(12);

impl Tools {
    pub(super) fn list_models(&self, project_id: &str, agent: &str) -> Outcome {
        let provider = choose_agent(&self.project(project_id)?, Some(agent))?;
        let list = self.models_of(project_id, provider, DESKTOP_WAIT)?;
        let models: Vec<Value> = list
            .models
            .iter()
            .map(|model| json!({ "model": model.id, "name": model.label }))
            .collect();
        Ok(json!({
            "agent": provider.as_str(),
            "models": models,
            "used_without_a_choice": list.preferred_model,
        }))
    }

    /// The model of `provider` the user means by `wanted`.
    pub(super) fn choose_model(
        &self,
        project_id: &str,
        provider: ProviderId,
        wanted: &str,
    ) -> Result<ModelOptionDto, String> {
        let list = self.models_of(project_id, provider, BEFORE_CHAT)?;
        find_model(&list.models, wanted).cloned().map_err(|names| {
            format!(
                "No chat was started: `{wanted}` does not name exactly one model of {}. It could \
                 be: {names}. If the model belongs to another agent, name that agent.",
                provider.display_name()
            )
        })
    }

    /// Asks the desktop, which starts the agent's CLI the first time and then remembers the list.
    fn models_of(
        &self,
        project_id: &str,
        provider: ProviderId,
        limit: Duration,
    ) -> Result<ProviderModelsDto, String> {
        let (reply, answer) = ProviderModelsReply::new();
        self.send(RemoteCommand::ListProviderModels {
            workspace_id: project_id.to_owned(),
            provider,
            reply,
        })?;
        let name = provider.display_name();
        let list = wait_at_most(limit, || answer.try_recv().ok())
            .ok_or_else(|| format!("{name} is still listing its models. Try again in a moment."))?;
        if list.models.is_empty() {
            let reason = list.error.unwrap_or_default();
            return Err(format!("The models of {name} are not known. {reason}")
                .trim_end()
                .to_owned());
        }
        Ok(list)
    }
}

/// The one model `wanted` names: by its ID or label, or else by words only it has. The error is
/// the names of those it could be.
fn find_model<'a>(
    models: &'a [ModelOptionDto],
    wanted: &str,
) -> Result<&'a ModelOptionDto, String> {
    let wanted = words(wanted);
    let exact = models
        .iter()
        .find(|model| words(&model.id) == wanted || words(&model.label) == wanted);
    if let Some(model) = exact {
        return Ok(model);
    }
    let fitting: Vec<_> = models
        .iter()
        .filter(|model| {
            let names = [words(&model.id), words(&model.label)].concat();
            !wanted.is_empty() && wanted.iter().all(|word| names.contains(word))
        })
        .collect();
    if let [model] = fitting.as_slice() {
        return Ok(model);
    }
    let all = || models.iter().collect();
    let could_be: Vec<_> = if fitting.is_empty() { all() } else { fitting };
    let names: Vec<&str> = could_be.iter().map(|model| model.label.as_str()).collect();
    Err(names.join(", "))
}

/// The words and numbers of a name: speech recognition writes `GPT-5.6` in many ways.
fn words(name: &str) -> Vec<String> {
    name.to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use creso_remote::ModelOptionDto;

    use super::find_model;

    #[test]
    fn a_spoken_name_finds_its_model_and_never_guesses() {
        let model = |id: &str, label: &str| ModelOptionDto {
            id: id.to_owned(),
            label: label.to_owned(),
            thinking: Vec::new(),
        };
        let models = [
            model("claude-opus-5-6", "Opus 5.6"),
            model("sonnet", "Sonnet"),
            model("sonnet[1m]", "Sonnet (1M context)"),
        ];
        let find = |wanted: &str| find_model(&models, wanted).map(|model| model.id.as_str());
        assert_eq!(find("opus"), Ok("claude-opus-5-6"));
        assert_eq!(find("Claude Opus 5 6"), Ok("claude-opus-5-6"));
        assert_eq!(find("sonnet"), Ok("sonnet"));
        assert_eq!(find("Sonnet 1M"), Ok("sonnet[1m]"));
        assert_eq!(
            find("Claude Sonnet"),
            Err(String::from("Opus 5.6, Sonnet, Sonnet (1M context)"))
        );
        assert!(find("").is_err());
    }
}
