use gpui::{
    Axis, Div, InteractiveElement as _, Length, ParentElement as _, Pixels, Stateful,
    StatefulInteractiveElement as _, Styled as _, blue, green, px, red,
};
use gpui_component::{
    AxisExt as _, FocusTrapElement, InteractiveElementExt, LengthExt as _, Placement, Side,
    animation,
};

#[test]
fn legacy_foundation_exports_remain_available() {
    assert!(Axis::Horizontal.is_horizontal());
    assert!(Axis::Vertical.is_vertical());
    assert_eq!(Placement::Top.axis(), Axis::Vertical);
    assert!(Side::Left.is_left());

    let length = Length::Definite(px(12.).into());
    let pixels: Option<Pixels> = length.to_pixels(px(16.).into(), px(16.));
    assert_eq!(pixels, Some(px(12.)));

    assert_eq!(animation::ease_in_cubic(0.5), 0.125);

    fn requires_interaction_extensions<T: FocusTrapElement + InteractiveElementExt>() {}
    requires_interaction_extensions::<Stateful<Div>>();
}

#[test]
fn base_crate_exports_the_same_foundation_types() {
    let legacy = gpui_component::Edges::all(1_u8);
    let base: gpui_base::Edges<u8> = legacy;

    assert_eq!(base.top, 1);
    assert_eq!(base.right, 1);
    assert_eq!(base.bottom, 1);
    assert_eq!(base.left, 1);
}

#[test]
fn motion_core_types_are_available_from_the_base_facade() {
    let timing = gpui_base::Timing::new(std::time::Duration::from_millis(100))
        .ease(gpui_base::Easing::Linear);
    assert_eq!(
        timing
            .sample(std::time::Duration::from_millis(50))
            .directed_progress,
        0.5
    );
}

#[test]
fn base_sheet_accepts_application_owned_overlay_and_surface() {
    fn build(cx: &mut gpui::App) {
        let _ = gpui_base::Sheet::new(cx)
            .overlay(gpui::div())
            .surface(gpui::div())
            .overlay_closable(false)
            .on_close(|_, _, _| {});
    }

    let _ = build;
}

#[test]
fn base_button_accepts_application_owned_state_styles() {
    let _button = gpui_base::Button::new("save")
        .accessibility_label("Save")
        .disabled(false)
        .on_click(|_, _, _| {})
        .child("Save")
        .bg(red())
        .hover(|style| style.bg(green()))
        .active(|style| style.bg(blue()))
        .focus_visible(|style| style.border_1());
}

#[test]
fn legacy_behavior_traits_are_the_base_traits() {
    fn selectable<T: gpui_base::Selectable>(value: T) -> T {
        value
    }
    fn disableable<T: gpui_base::Disableable>(value: T) -> T {
        value
    }

    let _ = selectable(gpui_component::button::Button::new("selectable"));
    let _ = disableable(gpui_component::button::Button::new("disableable"));
}

#[test]
fn legacy_measure_type_is_the_base_type() {
    fn accepts_base(_: gpui_base::Measure) {}
    accepts_base(gpui_component::Measure::new("compat"));
}

#[test]
fn base_progress_accepts_application_owned_indicator_content() {
    let _ = gpui_base::Progress::new("progress")
        .value(42.)
        .child(gpui_base::ProgressTrack::new())
        .child(gpui_base::ProgressIndicator::new().child(gpui::div()));
}

#[test]
fn base_input_accepts_application_owned_highlighters() {
    struct CustomHighlighter;

    impl gpui_base::input::InputHighlighter for CustomHighlighter {
        fn language(&self) -> gpui::SharedString {
            "custom".into()
        }

        fn update(
            &mut self,
            _: Option<gpui_base::input::InputEdit>,
            _: &gpui_base::input::Rope,
            _: bool,
            _: &mut gpui::Window,
            _: &mut gpui::Context<gpui_base::input::EditorState>,
        ) {
        }

        fn styles(
            &self,
            _: &std::ops::Range<usize>,
            _: &dyn gpui_base::input::HighlightStyleResolver,
        ) -> Vec<(std::ops::Range<usize>, gpui::HighlightStyle)> {
            Vec::new()
        }

        fn fold_ranges(&self, _: &gpui_base::input::Rope) -> Vec<gpui_base::input::FoldRange> {
            Vec::new()
        }
    }

    let factory: gpui_base::input::InputHighlighterFactory =
        std::rc::Rc::new(|_| Some(Box::new(CustomHighlighter)));
    let _ = factory;
}

#[test]
fn legacy_list_settings_are_the_base_type() {
    fn accepts_base(_: gpui_base::ListSettings) {}
    accepts_base(gpui_component::list::ListSettings::default());
}

#[test]
fn legacy_global_state_is_the_base_type() {
    fn accepts_base(_: &gpui_base::GlobalState) {}
    fn through_legacy(state: &gpui_component::GlobalState) {
        accepts_base(state);
    }

    let _ = through_legacy;
}

#[test]
fn legacy_popover_state_is_the_base_type() {
    fn accepts_base(_: &gpui_base::PopoverState) {}
    fn through_legacy(state: &gpui_component::popover::PopoverState) {
        accepts_base(state);
    }

    let _ = through_legacy;
}

#[test]
fn base_tooltip_positioner_uses_normal_children() {
    let _ = gpui_base::Tooltip::new("tooltip-popup")
        .child("Tooltip")
        .child("⌘K");
    let _ = gpui_base::TooltipPositioner::new(gpui::Bounds::default())
        .placement(gpui_component::Placement::Right)
        .child("Tooltip");
}

#[test]
fn transition_ids_accept_strings_and_named_channels() {
    let _: gpui_base::TransitionId = "opacity".into();
    let _: gpui_base::TransitionId = ("checkbox", "fill").into();

    fn requires_interpolation<T: gpui_base::Interpolate>() {}
    requires_interpolation::<f32>();
}

#[test]
fn element_ext_is_available_from_base_and_the_legacy_root() {
    use gpui_component::ElementExt as _;

    fn requires_base<T: gpui_base::ElementExt>() {}
    fn requires_legacy<T: gpui_component::ElementExt>() {}
    requires_base::<gpui::Div>();
    requires_legacy::<gpui::Div>();

    let _ = gpui::div().on_prepaint(|_, _, _| {});
}

#[test]
fn legacy_auto_scroll_path_reexports_the_base_type() {
    fn through_legacy_path(scroll: gpui_base::AutoScroll) -> gpui_component::scroll::AutoScroll {
        scroll
    }

    let _ = through_legacy_path(gpui_base::AutoScroll::default());
}
