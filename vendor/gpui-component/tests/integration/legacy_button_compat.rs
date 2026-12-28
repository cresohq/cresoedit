use gpui::{InteractiveElement as _, ParentElement as _, Styled as _, green, px, red};
use gpui_component::{
    Disableable as _, Icon, IconName, Selectable as _, Sizable as _, Size,
    button::{Button, ButtonCustomVariant, ButtonRounded, ButtonVariant, ButtonVariants as _},
    input::Enter,
};

#[test]
fn legacy_button_path_and_builder_surface_remain_available() {
    let button = Button::new("legacy-button")
        .label("Save")
        .icon(IconName::Check)
        .tooltip("Save changes")
        .tooltip_with_action(
            "Save changes",
            &Enter {
                secondary: false,
                shift: false,
            },
            Some("Button"),
        )
        .accessibility_id("settings.save")
        .primary()
        .with_variant(ButtonVariant::Secondary)
        .outline()
        .rounded(ButtonRounded::Large)
        .rounded(px(6.))
        .compact()
        .loading(false)
        .loading_icon(Icon::new(IconName::LoaderCircle))
        .dropdown_caret(true)
        .toggled(false)
        .disabled(false)
        .selected(true)
        .with_size(Size::Small)
        .tab_index(3)
        .tab_stop(true)
        .on_hover(|hovered, _, _| {
            let _: &bool = hovered;
        })
        .on_click(|event, _, _| {
            let _: &gpui::ClickEvent = event;
        })
        .child("application child")
        .bg(red())
        .hover(|style| style.bg(green()));

    assert!(button.is_selected());
}

#[test]
fn legacy_button_variants_and_rounding_types_remain_public() {
    let variants = [
        ButtonVariant::Default,
        ButtonVariant::Primary,
        ButtonVariant::Secondary,
        ButtonVariant::Danger,
        ButtonVariant::Info,
        ButtonVariant::Success,
        ButtonVariant::Warning,
        ButtonVariant::Ghost,
        ButtonVariant::Link,
        ButtonVariant::Text,
    ];
    assert!(variants[7].is_ghost());
    assert!(variants[8].is_link());
    assert!(variants[9].is_text());

    let _rounding = [
        ButtonRounded::None,
        ButtonRounded::Small,
        ButtonRounded::Medium,
        ButtonRounded::Large,
        ButtonRounded::Size(px(8.)),
    ];

    let _custom_constructor: fn(&gpui::App) -> ButtonCustomVariant = ButtonCustomVariant::new;
    let _custom_builders = (
        ButtonCustomVariant::color,
        ButtonCustomVariant::foreground,
        ButtonCustomVariant::hover,
        ButtonCustomVariant::active,
        ButtonCustomVariant::shadow,
    );

    let _variant_helpers = Button::new("variant-helpers")
        .primary()
        .secondary()
        .danger()
        .warning()
        .success()
        .info()
        .ghost()
        .link()
        .text();
}

#[test]
fn base_button_does_not_replace_legacy_button_module_path() {
    fn legacy(_: Button) {}
    fn base(_: gpui_base::Button) {}

    legacy(Button::new("legacy"));
    base(gpui_base::Button::new("base"));
}
