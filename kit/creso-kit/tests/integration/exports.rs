// Modified for creso-kit; see kit/ORIGIN.md.
//! Every path `creso-kit` promises resolves, under every feature set.
//!
//! These are compile-time checks: each `use` or type alias fails to build if
//! a re-export goes missing or moves, which is the regression that matters
//! for an umbrella crate.

#![allow(unused_imports, dead_code)]

/// `use creso_kit::*;` alone is GPUI, so a file needs nothing else for it.
mod glob_is_gpui {
    use creso_kit::*;

    type Element = Div;
    type Window_ = Window;
    type App_ = App;
    type Geometry = Size<Pixels>;

    actions!(exports, [Quit]);

    #[derive(Action, Clone, PartialEq)]
    struct DerivedAction;

    #[derive(IntoElement)]
    struct DerivedElement;

    impl RenderOnce for DerivedElement {
        fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
            div()
        }
    }

    fn build() -> impl IntoElement {
        div().child("hello").bg(red())
    }

    fn startup(cx: &mut App) {
        creso_kit::init(cx);
        let _ = creso_kit::application;
    }
}

/// Importing only the macro must not require a transitive crate named `gpui`.
mod selective_actions_import {
    use creso_kit::actions;

    actions!(exports, [SelectivelyImportedAction]);

    fn assert_action<T: creso_kit::Action>() {}

    fn action_is_from_the_facade() {
        assert_action::<SelectivelyImportedAction>();
    }
}

/// `creso_kit::gpui` is hidden but kept, for code that keeps `gpui::…` paths.
mod gpui_by_name {
    use creso_kit::*;

    type Through = gpui::Window;
    type Spelled = creso_kit::gpui::Window;
}

/// The layers that are always present.
mod always {
    type Base = creso_kit::base::Button;
    const _APPLICATION: fn() -> creso_kit::Application = creso_kit::application;
    const _PLATFORM_APPLICATION: fn() -> creso_kit::Application = creso_kit::platform::application;
    const _INIT: fn(&mut creso_kit::App) = creso_kit::init;
}

#[cfg(feature = "component")]
mod component {
    use creso_kit::component::button::*;
    use creso_kit::component::{ActiveTheme, Root, Size};
    use creso_kit::*;

    type Sizing = Size;

    fn theme(cx: &App) -> Hsla {
        cx.theme().background
    }

    fn button() -> Button {
        Button::new("ok").primary()
    }

    const _INIT: fn(&mut App) = creso_kit::component::init;
}

#[cfg(feature = "assets")]
mod assets {
    type Assets = creso_kit::assets::Assets;
}

/// The opt-in facade feature enables GPUI's feature-gated profiler API.
#[cfg(feature = "profiler")]
use creso_kit::profiler::WindowProfiler;
