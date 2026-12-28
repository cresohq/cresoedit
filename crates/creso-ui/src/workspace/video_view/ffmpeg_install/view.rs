//! Rendering of the `FFmpeg` offer in a video tab.

use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _};
use creso_kit::{
    Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use creso_media::install::DOWNLOAD_PAGE;

use super::super::render::system_player_button;
use super::FfmpegInstall;
use super::state::InstallPhase;
use crate::install_prompt::{command_box, output_box};

const CARD_WIDTH_PX: f32 = 480.0;

impl Render for FfmpegInstall {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("FfmpegInstall");
        let theme = cx.theme();
        let mut card = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_2()
            // Centered, and scrolling from the top in a pane that is too short.
            .m_auto()
            .w_full()
            .max_w(px(CARD_WIDTH_PX))
            .p_4()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(tr!("workspace.ffmpeg_install.ffmpeg_is_not_installed")),
            )
            .child(tr!("workspace.ffmpeg_install.cresoedit_plays_videos_and_sound_with"))
            .child(self.status());
        if let InstallPhase::Failed(output) = self.state.phase() {
            card = card.child(output_box("ffmpeg-install-output", output.clone(), cx));
        }
        if let Some(command) = self.state.command_line() {
            card = card.child(div().text_color(theme.foreground).child(command_box(
                "ffmpeg-install-copy",
                command,
                cx,
            )));
        }
        div()
            .id("ffmpeg-install")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .overflow_y_scroll()
            .child(card.child(self.render_buttons(cx)))
    }
}

impl FfmpegInstall {
    /// What happens now, or what the command below is for.
    fn status(&self) -> String {
        let installer = self
            .state
            .installer_name()
            .unwrap_or_else(|| tr!("workspace.ffmpeg_install.a_package_manager"));
        match self.state.phase() {
            InstallPhase::Checking => {
                String::from(tr!("workspace.ffmpeg_install.looking_for_a_way_to_install"))
            }
            InstallPhase::Ready => tr!("workspace.ffmpeg_install.install_it_with", installer),
            InstallPhase::Manual if self.state.command_line().is_some() => String::from(tr!(
                "workspace.ffmpeg_install.install_it_with_this_command_in"
            )),
            InstallPhase::Manual => String::from(tr!(
                "workspace.ffmpeg_install.install_it_with_your_systems_package"
            )),
            InstallPhase::Installing => {
                tr!(
                    "workspace.ffmpeg_install.installing_ffmpeg_with_this_can_take",
                    installer
                )
            }
            InstallPhase::Cancelling => tr!("workspace.ffmpeg_install.stopping", installer),
            InstallPhase::Failed(_) => {
                String::from(tr!("workspace.ffmpeg_install.the_install_failed"))
            }
            InstallPhase::Installed => {
                String::from(tr!("workspace.ffmpeg_install.ffmpeg_is_installed"))
            }
        }
    }

    fn render_buttons(&self, cx: &Context<'_, Self>) -> Div {
        let install = |label: &'static str| {
            Button::new("ffmpeg-install-run")
                .debug_selector(|| String::from("ffmpeg-install-run"))
                .small()
                .primary()
                .label(label)
        };
        let mut buttons = div().flex().flex_row().flex_wrap().items_center().gap_2();
        let phase = self.state.phase();
        buttons = match phase {
            InstallPhase::Checking | InstallPhase::Installed => buttons,
            InstallPhase::Ready | InstallPhase::Failed(_) => {
                let label = if *phase == InstallPhase::Ready {
                    tr!("workspace.ffmpeg_install.install_ffmpeg")
                } else {
                    tr!("common.try_again")
                };
                buttons
                    .child(install(label).on_click(cx.listener(|this, _, _, cx| this.install(cx))))
            }
            InstallPhase::Manual => buttons.child(
                Button::new("ffmpeg-install-retry")
                    .debug_selector(|| String::from("ffmpeg-install-retry"))
                    .small()
                    .primary()
                    .label(tr!("common.retry"))
                    .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
            ),
            InstallPhase::Installing | InstallPhase::Cancelling => {
                let cancelling = *phase == InstallPhase::Cancelling;
                buttons
                    .child(
                        install(tr!("workspace.ffmpeg_install.installing"))
                            .loading(true)
                            .disabled(true),
                    )
                    .child(
                        Button::new("ffmpeg-install-cancel")
                            .debug_selector(|| String::from("ffmpeg-install-cancel"))
                            .small()
                            .ghost()
                            .label(if cancelling {
                                tr!("workspace.ffmpeg_install.cancelling")
                            } else {
                                tr!("common.cancel")
                            })
                            .disabled(cancelling)
                            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                    )
            }
        };
        buttons = buttons.child(system_player_button(self.path.clone()));
        if matches!(phase, InstallPhase::Manual | InstallPhase::Failed(_)) {
            buttons = buttons.child(
                Button::new("ffmpeg-install-docs")
                    .small()
                    .link()
                    .label(tr!("workspace.ffmpeg_install.download_ffmpeg"))
                    .on_click(|_, _, cx| cx.open_url(DOWNLOAD_PAGE)),
            );
        }
        buttons
    }
}
