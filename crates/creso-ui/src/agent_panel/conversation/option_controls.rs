//! How the composer shows an agent's config options: a short label and an icon that says what
//! the option is, so a row of `Off ▾ Off ▾` buttons stays readable. The option's name is in the
//! tooltip.

use creso_agents::ConfigOption;
use creso_kit::assets::IconName as LucideIcon;

/// Marker that agents append to the choice they recommend. The picker still shows it; the
/// button leaves it out so the composer row keeps its room.
const RECOMMENDED_SUFFIX: &str = "(recommended)";

/// `label` without a trailing `(recommended)`, for the option button.
pub(crate) fn compact_choice_label(label: &str) -> &str {
    let trimmed = label.trim_end();
    let Some(split) = trimmed.len().checked_sub(RECOMMENDED_SUFFIX.len()) else {
        return label;
    };
    match (trimmed.get(..split), trimmed.get(split..)) {
        (Some(head), Some(tail)) if tail.eq_ignore_ascii_case(RECOMMENDED_SUFFIX) => {
            let head = head.trim_end();
            if head.is_empty() { label } else { head }
        }
        _ => label,
    }
}

/// Icon in front of the option's value. The model keeps its plain name: it is the one option
/// every agent has, and its value already says what it is.
pub(crate) fn option_icon(opt: &ConfigOption) -> Option<LucideIcon> {
    if opt.is_model_option() {
        return None;
    }
    if opt.is_thought_option() {
        return Some(LucideIcon::Brain);
    }
    Some(match opt.category.as_deref() {
        Some("speed") => LucideIcon::Zap,
        Some("model_config") => LucideIcon::Sparkles,
        _ => LucideIcon::SlidersHorizontal,
    })
}

#[cfg(test)]
mod tests {
    use creso_agents::ConfigOption;
    use creso_kit::assets::IconName as LucideIcon;

    use super::{compact_choice_label, option_icon};

    fn option(id: &str, category: Option<&str>) -> ConfigOption {
        ConfigOption {
            id: id.to_owned(),
            category: category.map(str::to_owned),
            label: id.to_owned(),
            current_value: String::new(),
            choices: Vec::new(),
        }
    }

    #[test]
    fn the_recommended_marker_is_left_out_of_the_button() {
        assert_eq!(compact_choice_label("Default (recommended)"), "Default");
        assert_eq!(compact_choice_label("Opus (Recommended)  "), "Opus");
        assert_eq!(compact_choice_label("Sonnet"), "Sonnet");
        assert_eq!(compact_choice_label("(recommended)"), "(recommended)");
        assert_eq!(
            compact_choice_label("Fast (recommended) mode"),
            "Fast (recommended) mode"
        );
        assert_eq!(compact_choice_label("Größe (recommended)"), "Größe");
        assert_eq!(compact_choice_label(""), "");
    }

    #[test]
    fn every_option_but_the_model_gets_an_icon() {
        assert_eq!(option_icon(&option("model", Some("model"))), None);
        assert_eq!(
            option_icon(&option("effort", Some("thought_level"))),
            Some(LucideIcon::Brain)
        );
        assert_eq!(
            option_icon(&option("fast_mode", Some("speed"))),
            Some(LucideIcon::Zap)
        );
        assert_eq!(
            option_icon(&option("ultracode", Some("model_config"))),
            Some(LucideIcon::Sparkles)
        );
        assert_eq!(
            option_icon(&option("mode", Some("mode"))),
            Some(LucideIcon::SlidersHorizontal)
        );
        assert_eq!(
            option_icon(&option("something", None)),
            Some(LucideIcon::SlidersHorizontal)
        );
    }
}
