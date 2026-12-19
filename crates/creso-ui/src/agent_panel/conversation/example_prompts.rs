//! Example questions in an empty chat while the built-in MCP server is on: clicking one fills
//! the message field, so the user sees that agents can explain and set up CresoEdit.

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{Div, ParentElement as _, Styled as _, div};

use crate::agent_panel::{AgentPanelView, AgentSessionRef};

/// The example prompts, in order.
pub(super) const EXAMPLE_PROMPTS: &[&str] =
    &["How do I set up a routine?", "Set up CresoEdit for Python"];

impl AgentPanelView {
    /// The example prompts of a chat without messages, `None` otherwise.
    pub(super) fn render_example_prompts(&self, session: AgentSessionRef<'_>) -> Option<Div> {
        let empty = session.state.messages.is_empty() && session.state.prompt_queue.is_empty();
        if !empty || !self.state.config.agent_help.is_shown() {
            return None;
        }
        let buttons = EXAMPLE_PROMPTS.iter().enumerate().map(|(index, prompt)| {
            Button::new(("agent-example-prompt", index))
                .xsmall()
                .ghost()
                .label(*prompt)
                .on_click(self.workspace_listener(move |ws, _, window, cx| {
                    let input = ws.agent_state(cx).prompt_input.clone();
                    input.update(cx, |input, cx| input.set_value(*prompt, window, cx));
                    ws.focus_agent_prompt_input(window, cx);
                }))
        });
        Some(div().flex().flex_wrap().gap_1().px_2().children(buttons))
    }
}
