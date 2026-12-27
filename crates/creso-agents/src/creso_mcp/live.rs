//! Tools of the agent in a Live call (`creso-live` runs them). No other session gets them.

use serde_json::{Value, json};

/// Lists the projects CresoEdit knows.
pub const TOOL_LIST_PROJECTS: &str = "live_list_projects";
/// Lists the chats of one project.
pub const TOOL_LIST_CHATS: &str = "live_list_chats";
/// Lists the models of one agent.
pub const TOOL_LIST_MODELS: &str = "live_list_models";
/// Reads the end of one chat.
pub const TOOL_READ_CHAT: &str = "live_read_chat";
/// Starts a chat with its first message.
pub const TOOL_START_CHAT: &str = "live_start_chat";
/// Sends a message to a chat.
pub const TOOL_SEND_MESSAGE: &str = "live_send_message";
/// Has CresoEdit ask the user about a waiting request.
pub const TOOL_ASK_REQUEST: &str = "live_ask_request";
/// Makes a saved project available to paired devices.
pub const TOOL_MAKE_AVAILABLE: &str = "live_make_project_available";
/// Creates a project.
pub const TOOL_CREATE_PROJECT: &str = "live_create_project";

/// Every tool of a Live call.
pub const LIVE_TOOLS: &[&str] = &[
    TOOL_LIST_PROJECTS,
    TOOL_LIST_CHATS,
    TOOL_LIST_MODELS,
    TOOL_READ_CHAT,
    TOOL_START_CHAT,
    TOOL_SEND_MESSAGE,
    TOOL_ASK_REQUEST,
    TOOL_MAKE_AVAILABLE,
    TOOL_CREATE_PROJECT,
];

/// Longest a Live tool waits for CresoEdit, in seconds.
pub const LIVE_WAIT_SECS: u64 = 30;

/// Tool descriptors for `tools/list`.
pub(super) fn tool_definitions() -> Vec<Value> {
    let text = |description: &str| json!({ "type": "string", "description": description });
    let project = text("`project_id` from live_list_projects.");
    let chat = text("`chat_id` from live_list_chats.");
    vec![
        tool(
            TOOL_LIST_PROJECTS,
            "List every project CresoEdit knows (open, always available, and only saved) with its Git branch and how many of its chats work, wait for the user, or failed. Projects without a `project_id` are only saved: make them available first.",
            &json!({}),
            &[],
            true,
        ),
        tool(
            TOOL_LIST_CHATS,
            "List the chats of a project with their agent, model, state, and title, and the agents a new chat can use.",
            &json!({ "project_id": project }),
            &["project_id"],
            true,
        ),
        tool(
            TOOL_LIST_MODELS,
            "List the models a new chat can use with an agent, and the one it uses when the user names none.",
            &json!({
                "project_id": project,
                "agent": text("Agent from live_list_chats, for example `claude` or `codex`."),
            }),
            &["project_id", "agent"],
            true,
        ),
        tool(
            TOOL_READ_CHAT,
            "Read the last messages of a chat, what it is doing, and the request it waits with.",
            &json!({ "project_id": project, "chat_id": chat }),
            &["project_id", "chat_id"],
            true,
        ),
        tool(
            TOOL_START_CHAT,
            "Start a new agent chat in a project and give it a task. Returns at once; CresoEdit tells you when it is done or needs the user.",
            &json!({
                "project_id": project,
                "message": text("The task, complete and in the user's language. The new agent knows nothing of this conversation."),
                "agent": text("Optional agent from live_list_chats. Only when the user named one, or a model that belongs to it."),
                "model": text("Optional model, by its name or `model` from live_list_models. Only when the user named one."),
            }),
            &["project_id", "message"],
            false,
        ),
        tool(
            TOOL_SEND_MESSAGE,
            "Send a message to an existing chat. Returns at once; CresoEdit tells you when it is done or needs the user.",
            &json!({ "project_id": project, "chat_id": chat, "message": text("The message.") }),
            &["project_id", "chat_id", "message"],
            false,
        ),
        tool(
            TOOL_ASK_REQUEST,
            "Have CresoEdit read out the permission request or plan a chat waits with, and take the user's yes or no. You can never answer a request yourself.",
            &json!({ "project_id": project, "chat_id": chat }),
            &["project_id", "chat_id"],
            true,
        ),
        tool(
            TOOL_MAKE_AVAILABLE,
            "Make a saved project available on the phone. Only when the user asks for it.",
            &json!({ "path": text("`path` of the saved project from live_list_projects.") }),
            &["path"],
            false,
        ),
        tool(
            TOOL_CREATE_PROJECT,
            "Create a new, empty project with a Git repository. Only when the user asks for it.",
            &json!({ "name": text("Name of the new folder, for example `weather-app`.") }),
            &["name"],
            false,
        ),
    ]
}

fn tool(
    name: &str,
    description: &str,
    properties: &Value,
    required: &[&str],
    reads: bool,
) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        },
        "annotations": {
            "readOnlyHint": reads,
            "destructiveHint": false,
            "openWorldHint": false,
        },
    })
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::{LIVE_TOOLS, tool_definitions};
    use crate::creso_mcp::ToolAccess;
    use crate::creso_mcp::protocol::tool_definitions_for;

    #[test]
    fn only_live_sessions_get_the_live_tools() {
        let names: Vec<String> = tool_definitions()
            .iter()
            .filter_map(|tool| tool.get("name").and_then(Value::as_str))
            .map(ToOwned::to_owned)
            .collect();
        assert_eq!(names, LIVE_TOOLS);
        assert_eq!(ToolAccess::from_env(Some("live")), ToolAccess::LIVE);
        assert_eq!(ToolAccess::LIVE.to_env(), "live");
        let everything_else = ToolAccess {
            inspect: true,
            delegate: true,
            propose: true,
            propose_mcp: true,
            live: false,
        };
        for tool in LIVE_TOOLS {
            assert!(ToolAccess::LIVE.allows(tool));
            assert!(!everything_else.allows(tool));
        }
        assert!(!ToolAccess::LIVE.allows("propose_changes"));
        let listed = tool_definitions_for(ToolAccess::LIVE);
        assert_eq!(listed.as_array().map(Vec::len), Some(LIVE_TOOLS.len()));
    }
}
