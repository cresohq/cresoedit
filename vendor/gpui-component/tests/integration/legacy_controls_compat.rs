use gpui::{
    InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
    blue, green, red,
};
use gpui_component::{
    Disableable as _, Selectable as _, Sizable as _, Size, checkbox::Checkbox, switch::Switch,
};

#[test]
fn legacy_checkbox_builder_and_traits_remain_available() {
    let checkbox = Checkbox::new("legacy-checkbox")
        .label("Remember me")
        .tooltip("Stored on this device")
        .checked(true)
        .selected(false)
        .disabled(false)
        .with_size(Size::Small)
        .tab_index(2)
        .tab_stop(true)
        .on_click(|next, _, _| {
            let _: &bool = next;
        })
        .child("application child")
        .bg(red())
        .hover(|style| style.bg(green()))
        .active(|style| style.bg(blue()))
        .focus_visible(|style| style.border_1());

    assert!(!checkbox.is_selected());
}

#[test]
fn legacy_switch_builder_and_trait_methods_remain_available() {
    let _switch = Switch::new("legacy-switch")
        .label("Airplane mode")
        .tooltip("Disable wireless radios")
        .checked(true)
        .disabled(false)
        .with_size(Size::Large)
        .color(green())
        .on_click(|next, _, _| {
            let _: &bool = next;
        })
        .bg(red());
}

#[test]
fn base_controls_do_not_replace_legacy_module_paths() {
    fn legacy_checkbox(_: Checkbox) {}
    fn legacy_switch(_: Switch) {}
    fn base_checkbox(_: gpui_base::Checkbox) {}
    fn base_switch(_: gpui_base::Switch) {}

    legacy_checkbox(Checkbox::new("legacy"));
    legacy_switch(Switch::new("legacy"));
    base_checkbox(gpui_base::Checkbox::new("base"));
    base_switch(gpui_base::Switch::new("base"));
}
