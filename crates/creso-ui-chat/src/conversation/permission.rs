use crate::AgentPanelView;
use crate::event_ui::Asking;
use creso_agents::{ApprovalMode, PermissionOptionKind, PermissionRequest};
use creso_kit::component::{
    ActiveTheme, Sizable,
    button::{Button, ButtonVariants},
};
use creso_kit::{
    Context, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div,
};

impl AgentPanelView {
    /// The agent's question with its options; `mode_buttons` adds the approval mode shortcuts.
    pub(crate) fn render_permission_bar(
        &self,
        chat: &Asking,
        perm: &PermissionRequest,
        mode_buttons: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;

        let mut buttons = div().flex().flex_row().flex_wrap().gap_1p5();
        for (idx, opt) in perm.options.iter().enumerate() {
            let req_id = perm.request_id.clone();
            let opt_id = opt.option_id.clone();
            let asking = chat.clone();
            let (bg, text_col) = match opt.kind {
                PermissionOptionKind::AllowOnce | PermissionOptionKind::AllowAlways => {
                    (theme.primary, theme.primary_foreground)
                }
                PermissionOptionKind::RejectOnce | PermissionOptionKind::RejectAlways => {
                    (theme.danger, theme.primary_foreground)
                }
            };
            buttons = buttons.child(
                div()
                    .id(("perm-btn", (chat.number() << 8) ^ (idx as u64)))
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(bg)
                    .text_xs()
                    .text_color(text_col)
                    .cursor_pointer()
                    .on_click(self.workspace_listener(move |this, _, _, cx| {
                        this.respond_agent_permission(&asking, req_id.clone(), opt_id.clone(), cx);
                    }))
                    .child(opt.label.clone()),
            );
        }

        if mode_buttons {
            buttons = buttons
                .child(
                    Button::new(("perm-enable-smart-auto-btn", chat.number()))
                        .xsmall()
                        .ghost()
                        .label(tr!("agents.permission.auto"))
                        .tooltip(tr!("agents.permission.auto_decide_allow_safe_workspace"))
                        .on_click(self.workspace_listener(|this, _, _, cx| {
                            this.set_agent_approval_mode(ApprovalMode::Auto, cx);
                        })),
                )
                .child(
                    Button::new(("perm-enable-auto-btn", chat.number()))
                        .xsmall()
                        .ghost()
                        .label(tr!("agents.permission.full_auto"))
                        .tooltip(creso_i18n::library_text(
                            ApprovalMode::AutoApprove.description(),
                        ))
                        .on_click(self.workspace_listener(|this, _, _, cx| {
                            this.set_agent_approval_mode(ApprovalMode::AutoApprove, cx);
                        })),
                );
        }

        let mut box_div = div()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2()
            .rounded_md()
            .bg(theme.warning.opacity(0.12))
            .border_1()
            .border_color(theme.warning.opacity(0.5))
            .child(
                div()
                    .text_xs()
                    .font_weight(creso_kit::FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child(perm.title.clone()),
            );

        if !perm.detail.is_empty() {
            box_div = box_div.child(
                div()
                    .p_1p5()
                    .rounded_sm()
                    .bg(theme.background)
                    .text_xs()
                    .text_color(muted)
                    .child(perm.detail.clone()),
            );
        }

        box_div.child(buttons)
    }
}
