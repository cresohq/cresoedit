use serde_json::json;

use super::{ParsedSuggestion, launch_env, parse_prompt_suggestions};
use crate::protocol::acp::mapping::map_session_update;
use crate::test_fixtures::launch_spec;
use crate::{AgentEvent, ProviderId, SessionLaunchSpec};

#[test]
fn claude_is_told_to_suggest_only_when_suggestions_are_on() {
    let own = (String::from("OWN"), String::from("x"));
    let turned_on = (
        String::from("CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION"),
        String::from("1"),
    );
    for (case, provider, prompt_suggestions, oneshot_text, told) in [
        ("on", ProviderId::Claude, true, false, true),
        ("off", ProviderId::Claude, false, false, false),
        ("oneshot", ProviderId::Claude, true, true, false),
        ("other agent", ProviderId::Codex, true, false, false),
    ] {
        let spec = SessionLaunchSpec {
            prompt_suggestions,
            oneshot_text,
            extra_env: vec![own.clone()],
            ..launch_spec(provider, "agent", std::path::PathBuf::from("/repo"))
        };
        let mut expected = Vec::from_iter(told.then(|| turned_on.clone()));
        // The chat's own variables come last, so they win.
        expected.push(own.clone());
        assert_eq!(launch_env(&spec), expected, "{case}");
    }
}

#[test]
fn parses_text_suggestion_and_joins_blocks() {
    let update = json!({
        "sessionUpdate": "prompt_suggestions_update",
        "suggestions": [{
            "prompt": [
                { "type": "text", "text": "write step 2 " },
                { "type": "text", "text": "as code\nwith tests" }
            ]
        }]
    });
    assert_eq!(
        parse_prompt_suggestions(&update),
        ParsedSuggestion::Suggested(String::from("write step 2 as code\nwith tests"))
    );
}

#[test]
fn empty_list_and_blank_text_clear_the_suggestion() {
    for (name, update) in [
        (
            "empty list",
            json!({ "sessionUpdate": "prompt_suggestions_update", "suggestions": [] }),
        ),
        (
            "blank text block",
            json!({
                "sessionUpdate": "prompt_suggestions_update",
                "suggestions": [{ "prompt": [{ "type": "text", "text": "  \n\t " }] }]
            }),
        ),
    ] {
        assert_eq!(
            parse_prompt_suggestions(&update),
            ParsedSuggestion::Cleared,
            "{name}"
        );
    }
}

#[test]
fn ignores_unknown_shapes() {
    for (name, update) in [
        ("missing suggestions", json!({})),
        ("non-array suggestions", json!({ "suggestions": "hello" })),
        (
            "unknown item shape",
            json!({ "suggestions": [{ "text": "hi" }] }),
        ),
        (
            "non-text content block",
            json!({ "suggestions": [{ "prompt": [{ "type": "image", "data": "..." }] }] }),
        ),
        (
            "missing text field",
            json!({ "suggestions": [{ "prompt": [{ "type": "text" }] }] }),
        ),
    ] {
        assert_eq!(
            parse_prompt_suggestions(&update),
            ParsedSuggestion::Unknown,
            "{name}"
        );
    }
}

#[test]
fn skips_unknown_entry_and_takes_next_valid_suggestion() {
    let update = json!({
        "suggestions": [
            { "prompt": [{ "type": "resource", "uri": "file:///a" }] },
            { "prompt": [{ "type": "text", "text": "  run the tests  " }] }
        ]
    });
    assert_eq!(
        parse_prompt_suggestions(&update),
        ParsedSuggestion::Suggested(String::from("run the tests"))
    );
}

#[test]
fn maps_prompt_suggestions_update_and_ignores_unknown_shapes()
-> Result<(), Box<dyn std::error::Error>> {
    let suggested = json!({
        "sessionId": "s1",
        "update": {
            "sessionUpdate": "prompt_suggestions_update",
            "suggestions": [{ "prompt": [{ "type": "text", "text": "write step 2 as code" }] }]
        }
    });
    let Some(AgentEvent::PromptSuggestionsUpdated {
        local_id,
        suggestion,
    }) = map_session_update(9, "s1", &suggested)
    else {
        return Err("expected PromptSuggestionsUpdated".into());
    };
    assert_eq!(local_id, 9);
    assert_eq!(suggestion.as_deref(), Some("write step 2 as code"));

    let cleared = json!({
        "sessionId": "s1",
        "update": { "sessionUpdate": "prompt_suggestions_update", "suggestions": [] }
    });
    assert!(matches!(
        map_session_update(9, "s1", &cleared),
        Some(AgentEvent::PromptSuggestionsUpdated {
            local_id: 9,
            suggestion: None
        })
    ));

    let unknown = json!({
        "sessionId": "s1",
        "update": { "sessionUpdate": "prompt_suggestions_update", "suggestions": [{ "unexpected": 1 }] }
    });
    assert!(map_session_update(9, "s1", &unknown).is_none());
    Ok(())
}
