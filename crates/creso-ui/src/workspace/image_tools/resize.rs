use creso_extensions::image_api::{ImageSize, RasterFormat, ResizeSettings};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement, Styled,
    Subscription, div, px,
};
use num_traits::ToPrimitive as _;

use super::CresoWorkspace;

pub(crate) struct ResizeControls {
    scale: Entity<SliderState>,
    quality: Option<Entity<SliderState>>,
    _scale_observer: Subscription,
    _quality_observer: Option<Subscription>,
}

impl ResizeControls {
    pub(super) fn new(format: RasterFormat, cx: &mut Context<'_, CresoWorkspace>) -> Self {
        let scale = percent_slider(75.0, cx);
        let quality = (format == RasterFormat::Jpeg).then(|| percent_slider(80.0, cx));
        let scale_observer = cx.observe(&scale, |_, _, cx| cx.notify());
        let quality_observer = quality
            .as_ref()
            .map(|state| cx.observe(state, |_, _, cx| cx.notify()));
        Self {
            scale,
            quality,
            _scale_observer: scale_observer,
            _quality_observer: quality_observer,
        }
    }

    pub(super) fn settings(&self, cx: &App) -> Option<ResizeSettings> {
        let scale_percent = slider_value(&self.scale, cx)?;
        let jpeg_quality = match &self.quality {
            Some(quality) => Some(slider_value(quality, cx)?),
            None => None,
        };
        Some(ResizeSettings {
            scale_percent,
            jpeg_quality,
        })
    }

    pub(crate) fn render(
        &self,
        source: ImageSize,
        format: RasterFormat,
        disabled: bool,
        toolbar_at_bottom: bool,
        cx: &App,
    ) -> Option<AnyElement> {
        let settings = self.settings(cx)?;
        let output = settings.output_size(source, format)?;
        let theme = cx.theme();
        let panel = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_1()
            .px_3()
            .py_2()
            .border_color(theme.border)
            .bg(theme.secondary)
            .text_xs()
            .text_color(theme.secondary_foreground)
            .child(slider_row(
                "Size",
                &self.scale,
                format!(
                    "{}% · {}×{} px",
                    settings.scale_percent, output.width, output.height
                ),
                disabled,
            ));
        let panel = if toolbar_at_bottom {
            panel.border_t_1()
        } else {
            panel.border_b_1()
        };
        let quality = self
            .quality
            .as_ref()
            .zip(settings.jpeg_quality)
            .map(|(slider, quality)| {
                slider_row("JPEG quality", slider, format!("{quality}%"), disabled)
            });
        Some(panel.children(quality).into_any_element())
    }
}

fn percent_slider(initial: f32, cx: &mut Context<'_, CresoWorkspace>) -> Entity<SliderState> {
    cx.new(|_| SliderState::new().min(1.0).default_value(initial))
}

fn slider_value(slider: &Entity<SliderState>, cx: &App) -> Option<u8> {
    slider.read(cx).value().end().round().to_u8()
}

fn slider_row(
    label: &'static str,
    slider: &Entity<SliderState>,
    value: String,
    disabled: bool,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(div().w(px(82.0)).flex_shrink_0().child(label))
        .child(
            div().flex_1().min_w_0().max_w(px(260.0)).child(
                Slider::new(slider)
                    .accessibility_label(label)
                    .w_full()
                    .disabled(disabled),
            ),
        )
        .child(div().flex_shrink_0().child(value))
}
