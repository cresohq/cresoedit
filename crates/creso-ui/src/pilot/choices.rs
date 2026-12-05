//! Choices offered in the Pilot settings: base branches from the repository and models the
//! provider's chats already reported. Pure, so the lists are tested without GPUI.

use creso_agents::{ConfigOption, ModelInfo};
use creso_git::BranchInfo;

/// Remote whose branches can be the base branch (`origin/<base>` is what the Pilot fetches).
const BASE_REMOTE: &str = "origin/";

/// Branch names usable as the base branch: local branches and `origin/*` branches (without the
/// prefix), most recent first, without duplicates, `HEAD`, or the Pilot's own issue branches.
pub(crate) fn base_branch_choices(branches: &[BranchInfo]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for branch in branches {
        let name = if branch.is_remote {
            match branch.name.strip_prefix(BASE_REMOTE) {
                Some(name) => name,
                None => continue,
            }
        } else {
            branch.name.as_str()
        };
        if name.is_empty() || name == "HEAD" || name.starts_with("pilot/") {
            continue;
        }
        if !out.iter().any(|known| known == name) {
            out.push(name.to_owned());
        }
    }
    out
}

/// One selectable model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ModelChoice {
    /// Model id passed to the provider.
    pub(crate) id: String,
    /// Display label.
    pub(crate) label: String,
}

/// Models a provider reported in its chats: the model option's choices when there is one,
/// otherwise the plain model list. First label wins; order is kept.
pub(crate) fn model_choices<'a>(
    sources: impl IntoIterator<Item = (&'a [ConfigOption], &'a [ModelInfo])>,
) -> Vec<ModelChoice> {
    let mut out: Vec<ModelChoice> = Vec::new();
    let mut push = |id: &str, label: &str| {
        let id = id.trim();
        if !id.is_empty() && !out.iter().any(|known| known.id == id) {
            let label = if label.trim().is_empty() {
                id
            } else {
                label.trim()
            };
            out.push(ModelChoice {
                id: id.to_owned(),
                label: label.to_owned(),
            });
        }
    };
    for (options, models) in sources {
        match options.iter().find(|opt| opt.is_model_option()) {
            Some(option) => {
                for choice in &option.choices {
                    push(&choice.value, &choice.label);
                }
            }
            None => {
                for model in models {
                    push(&model.id, &model.display_name);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use creso_agents::{ConfigOption, ConfigOptionChoice, ModelInfo};
    use creso_git::BranchInfo;

    use super::{base_branch_choices, model_choices};

    fn branch(name: &str, is_remote: bool) -> BranchInfo {
        BranchInfo {
            name: name.to_owned(),
            is_current: false,
            is_remote,
            upstream: None,
            upstream_gone: false,
            ahead: 0,
            behind: 0,
            last_commit_subject: String::new(),
        }
    }

    #[test]
    fn base_branches_merge_local_and_origin() {
        let branches = [
            branch("develop", false),
            branch("pilot/3-fix", false),
            branch("origin/HEAD", true),
            branch("origin/develop", true),
            branch("origin/main", true),
            branch("upstream/other", true),
        ];
        assert_eq!(base_branch_choices(&branches), ["develop", "main"]);
    }

    fn model(id: &str, name: &str) -> ModelInfo {
        ModelInfo {
            id: id.to_owned(),
            display_name: name.to_owned(),
            description: None,
            is_default: false,
        }
    }

    #[test]
    fn models_prefer_the_model_option_and_dedupe() {
        let option = ConfigOption {
            id: String::from("model"),
            category: Some(String::from("model")),
            label: String::from("Model"),
            current_value: String::from("gpt-5"),
            choices: vec![
                ConfigOptionChoice {
                    value: String::from("gpt-5"),
                    label: String::from("GPT-5"),
                },
                ConfigOptionChoice {
                    value: String::from("gpt-5-mini"),
                    label: String::new(),
                },
            ],
        };
        let with_option = [option];
        let plain = [model("gpt-5", "duplicate"), model("o3", "o3 (slow)")];
        let ignored = [model("ignored", "Ignored")];
        let choices = model_choices([(&with_option[..], &ignored[..]), (&[][..], &plain[..])]);
        let ids: Vec<_> = choices.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["gpt-5", "gpt-5-mini", "o3"]);
        assert_eq!(choices.first().map(|c| c.label.as_str()), Some("GPT-5"));
        assert_eq!(choices.get(1).map(|c| c.label.as_str()), Some("gpt-5-mini"));
    }
}
