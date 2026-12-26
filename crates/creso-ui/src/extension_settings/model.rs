//! Pure logic of Settings → Extensions: reading typed input, showing values and describing
//! limits. No GPUI.

use creso_extensions::addons::settings::{SettingContribution, SettingType, valid_string};
use serde_json::{Number, Value};

/// Where an edited value is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Scope {
    /// For every project.
    Global,
    /// Only for the open project.
    Project,
}

/// What a text field's content means for `setting`: `Ok(None)` resets the value (the field is
/// empty), `Ok(Some(_))` stores it, `Err` explains what to change.
pub(crate) fn parse_input(
    setting: &SettingContribution,
    text: &str,
) -> Result<Option<Value>, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let value = match setting.kind {
        SettingType::Number => {
            let number: f64 = trimmed
                .parse()
                .ok()
                .filter(|number: &f64| number.is_finite())
                .ok_or_else(|| tr!("extensions.shared.enter_a_number_2").to_owned())?;
            number_value(number)
                .ok_or_else(|| tr!("extensions.shared.enter_a_number_2").to_owned())?
        }
        SettingType::String if valid_string(text) => Value::String(text.to_owned()),
        SettingType::String => {
            return Err(tr!("extensions.extension_settings.use_a_single_line_of_at").into());
        }
        _ => {
            return Err(tr!("extensions.extension_settings.this_setting_has_no_text_field").into());
        }
    };
    if setting.accepts(&value) {
        Ok(Some(value))
    } else {
        Err(limits(setting).map_or_else(
            || tr!("extensions.extension_settings.this_value_is_not_allowed").to_owned(),
            |limits| tr!("extensions.extension_settings.enter_a_number", limits),
        ))
    }
}

/// Whole numbers stay integers in the config; others are stored as decimals.
fn number_value(number: f64) -> Option<Value> {
    if number.fract() == 0.0 && number.abs() < 9.0e15 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a whole number below 2^53 converts exactly"
        )]
        let whole = number as i64;
        return Some(Value::from(whole));
    }
    Number::from_f64(number).map(Value::Number)
}

/// A value as shown in a field or label.
pub(crate) fn display(value: &Value) -> String {
    match value {
        Value::Bool(true) => tr!("extensions.shared.on").into(),
        Value::Bool(false) => tr!("extensions.shared.off").into(),
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

/// The allowed range of a number setting, for example `from 1 to 50`.
pub(crate) fn limits(setting: &SettingContribution) -> Option<String> {
    let format = |number: f64| display(&number_value(number).unwrap_or(Value::Null));
    match (setting.min_value(), setting.max_value()) {
        (Some(min), Some(max)) => Some(tr!(
            "extensions.extension_settings.from_to",
            min = format(min),
            max = format(max)
        )),
        (Some(min), None) => Some(tr!(
            "extensions.extension_settings.of_at_least",
            min = format(min)
        )),
        (None, Some(max)) => Some(tr!(
            "extensions.extension_settings.of_at_most",
            max = format(max)
        )),
        (None, None) => None,
    }
}

/// Placeholder of a text field: what applies while the field is empty.
pub(crate) fn placeholder(
    setting: &SettingContribution,
    inherited: Option<&Value>,
    scope: Scope,
) -> String {
    match (scope, inherited) {
        (Scope::Project, Some(value)) => tr!(
            "extensions.extension_settings.global",
            value = display(value)
        ),
        (Scope::Project, None) => tr!("extensions.extension_settings.global_not_set").into(),
        (Scope::Global, Some(value)) => tr!(
            "extensions.extension_settings.default",
            value = display(value)
        ),
        (Scope::Global, None) if setting.kind == SettingType::Number => limits(setting)
            .map_or_else(
                || tr!("extensions.extension_settings.not_set").into(),
                |limits| tr!("extensions.extension_settings.a_number", limits),
            ),
        (Scope::Global, None) => tr!("extensions.extension_settings.not_set").into(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn setting(value: &Value) -> Result<SettingContribution, serde_json::Error> {
        serde_json::from_value(value.clone())
    }

    #[test]
    fn numbers_are_parsed_within_their_limits() -> Result<(), serde_json::Error> {
        let limit =
            setting(&json!({"id": "l", "title": "L", "type": "number", "min": 1, "max": 50}))?;
        assert_eq!(parse_input(&limit, " 12 "), Ok(Some(json!(12))));
        assert_eq!(parse_input(&limit, "2.5"), Ok(Some(json!(2.5))));
        assert_eq!(parse_input(&limit, ""), Ok(None));
        assert_eq!(parse_input(&limit, "abc"), Err("Enter a number".into()));
        assert_eq!(parse_input(&limit, "NaN"), Err("Enter a number".into()));
        assert_eq!(
            parse_input(&limit, "99"),
            Err("Enter a number from 1 to 50".into())
        );
        assert_eq!(limits(&limit).as_deref(), Some("from 1 to 50"));
        assert_eq!(
            placeholder(&limit, None, Scope::Global),
            "A number from 1 to 50"
        );
        Ok(())
    }

    #[test]
    fn strings_keep_their_text_and_reject_line_breaks() -> Result<(), serde_json::Error> {
        let name = setting(&json!({"id": "n", "title": "N", "type": "string", "default": "x"}))?;
        assert_eq!(parse_input(&name, " a b"), Ok(Some(json!(" a b"))));
        assert!(parse_input(&name, "a\nb").is_err());
        assert_eq!(
            placeholder(&name, Some(&json!("x")), Scope::Global),
            "Default: x"
        );
        assert_eq!(
            placeholder(&name, Some(&json!("y")), Scope::Project),
            "Global: y"
        );
        Ok(())
    }

    #[test]
    fn values_are_shown_as_text() {
        assert_eq!(display(&json!(true)), "On");
        assert_eq!(display(&json!(3)), "3");
        assert_eq!(display(&json!("fast")), "fast");
    }
}
