//! The media tab's element tree: the picture (or the name of a sound file), the control bar, and the error state.

use std::path::PathBuf;

use creso_kit::assets::IconName;
use creso_kit::base::ElementExt as _;
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _};
use creso_kit::{
    AnyElement, Bounds, Context, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement as _, Pixels, Render,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, img, px, relative,
};

use super::controls::{bar_fraction, position_at, progress, time_label};
use super::{
    Phase, VIDEO_CONTEXT, VideoSeekBack, VideoSeekForward, VideoToggleMute, VideoTogglePlay,
    VideoView,
};

impl Render for VideoView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("VideoView");
        self.visibility.drawn();
        super::release_retired(cx);
        if self.phase == Phase::Idle {
            self.start_probe(cx);
        }
        let body = match &self.phase {
            Phase::Failed(message) => self.render_failure(message.clone(), cx),
            Phase::MissingFfmpeg(install) => install.clone().into_any_element(),
            Phase::Ready(_) if self.image.is_some() => self.render_picture(cx),
            Phase::Ready(info) if info.video.is_none() => self.render_sound(cx),
            _ => message(tr!("common.loading"), cx),
        };
        let controls = matches!(self.phase, Phase::Ready(_)).then(|| self.render_controls(cx));
        let focus = self.focus.clone();
        div()
            .id("video-view")
            .key_context(VIDEO_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &VideoTogglePlay, _, cx| this.toggle_play(cx)))
            .on_action(cx.listener(|this, _: &VideoSeekBack, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &VideoSeekForward, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &VideoToggleMute, _, cx| this.toggle_mute(cx)))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                focus.focus(window, cx);
            })
            .on_mouse_move(cx.listener(Self::on_scrub_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_scrub_end))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_scrub_end))
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .size_full()
            .bg(cx.theme().background)
            .child(body)
            .children(controls)
    }
}

fn message(text: &'static str, cx: &Context<'_, VideoView>) -> AnyElement {
    div()
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

/// The way out when the tab cannot play the file.
pub(super) fn system_player_button(path: PathBuf) -> Button {
    Button::new("video-open-system")
        .small()
        .label(tr!("workspace.video_view.open_in_system_player"))
        .on_click(move |_, _, cx| cx.open_with_system(&path))
}

impl VideoView {
    fn render_picture(&self, cx: &Context<'_, Self>) -> AnyElement {
        let picture = self
            .image
            .clone()
            .map(|image| img(image).size_full().object_fit(ObjectFit::Contain));
        div()
            .id("video-picture")
            .flex()
            .flex_1()
            .min_h(px(0.0))
            .items_center()
            .justify_center()
            .bg(creso_kit::black())
            .children(picture)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_play(cx)))
            .into_any_element()
    }

    /// What a sound file shows where a video has its picture.
    fn render_sound(&self, cx: &Context<'_, Self>) -> AnyElement {
        let theme = cx.theme();
        let name = self
            .path
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned());
        div()
            .id("video-sound")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap_3()
            .p_4()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(Icon::new(IconName::Volume2).size(px(48.0)))
            .child(div().max_w_full().truncate().child(name))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_play(cx)))
            .into_any_element()
    }

    fn render_failure(&self, message: String, cx: &Context<'_, Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .gap_2()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(div().max_w(px(480.0)).child(message))
            .child(system_player_button(self.path.clone()))
            .into_any_element()
    }

    fn render_controls(&self, cx: &Context<'_, Self>) -> AnyElement {
        let theme = cx.theme();
        let duration = self.duration();
        let shown = self
            .scrub
            .zip(duration)
            .map_or(self.position, |(fraction, duration)| {
                position_at(fraction, duration)
            });
        let fraction = self.scrub.unwrap_or_else(|| progress(shown, duration));
        let play_icon = if self.playing() {
            IconName::Pause
        } else {
            IconName::Play
        };
        let mute_icon = if self.muted {
            IconName::VolumeX
        } else {
            IconName::Volume2
        };
        let has_audio = self.info().is_some_and(|info| info.has_audio());
        let bar = self.bar.clone();
        let track = div()
            .id("video-seek")
            .flex_1()
            .h(px(16.0))
            .flex()
            .items_center()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_scrub_start))
            .on_prepaint(move |bounds: Bounds<Pixels>, _, _| {
                bar.set((f32::from(bounds.origin.x), f32::from(bounds.size.width)));
            })
            .child(
                div()
                    .w_full()
                    .h(px(4.0))
                    .rounded_full()
                    .bg(theme.muted_foreground.opacity(0.3))
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .w(relative(fraction))
                            .bg(theme.foreground),
                    ),
            );
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.title_bar)
            .child(
                Button::new("video-play")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(play_icon).xsmall())
                    .tooltip(if self.playing() {
                        tr!("workspace.video_view.pause_space")
                    } else {
                        tr!("workspace.video_view.play_space")
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_play(cx))),
            )
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(time_label(shown, duration)),
            )
            .child(track)
            .child(
                Button::new("video-mute")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(mute_icon).xsmall())
                    .disabled(!has_audio)
                    .tooltip(if self.muted {
                        tr!("workspace.video_view.unmute_m")
                    } else {
                        tr!("workspace.video_view.mute_m")
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_mute(cx))),
            )
            .into_any_element()
    }

    fn scrub_fraction(&self, x: Pixels) -> f32 {
        let (left, width) = self.bar.get();
        bar_fraction(f32::from(x), left, width)
    }

    fn on_scrub_start(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.focus.focus(window, cx);
        self.scrub = Some(self.scrub_fraction(event.position.x));
        cx.stop_propagation();
        cx.notify();
    }

    fn on_scrub_move(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.scrub.is_none() {
            return;
        }
        let fraction = self.scrub_fraction(event.position.x);
        if self.scrub != Some(fraction) {
            self.scrub = Some(fraction);
            cx.notify();
        }
    }

    fn on_scrub_end(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<'_, Self>) {
        if self.scrub.take().is_none() {
            return;
        }
        let fraction = self.scrub_fraction(event.position.x);
        if let Some(duration) = self.duration() {
            self.seek(position_at(fraction, duration), cx);
        }
        cx.notify();
    }
}
