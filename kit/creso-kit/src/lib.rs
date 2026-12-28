// Modified for creso-kit; see kit/ORIGIN.md.
//! GPUI Kit: one dependency for building desktop applications with GPUI.
//!
//! GPUI itself is a family of crates that move together. This crate depends on
//! the matching set for you, so an application lists `creso-kit` alone.
//! `use creso_kit::*;` is GPUI, and each layer is reachable by name:
//!
//! | Path           | Crate                 | Feature          |
//! | -------------- | --------------------- | ---------------- |
//! | `creso_kit::*` | `creso-kit-engine`    | always           |
//! | `platform`     | `creso-kit-platform`  | always           |
//! | [`base`]       | `creso-kit-base`      | always           |
//! | [`component`]  | `creso-kit-component` | `component` (on) |
//! | [`assets`]     | `creso-kit-assets`    | `assets` (on)    |
//!
//! `application` opens the platform. [`init`] initializes the enabled layers:
//!
//! ```no_run
//! use creso_kit::{component::label::Label, *};
//!
//! actions!(hello, [Quit]);
//!
//! struct Hello;
//!
//! impl Render for Hello {
//!     fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
//!         div().child(Label::new("Hello, World!"))
//!     }
//! }
//!
//! fn main() {
//!     // `Assets` bundles the icons components draw; without it they render blank.
//!     creso_kit::application()
//!         .with_assets(creso_kit::assets::Assets)
//!         .run(|cx| {
//!             creso_kit::init(cx);
//!             creso_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Hello))
//!                 .detach_and_log_err(cx);
//!         });
//! }
//! ```
//!
//! See [`component`] for the same program with the styled component library.

/// Defines unit actions without requiring consumers to depend on GPUI under the
/// crate name `gpui`.
///
/// GPUI's original macro spells its derive as `gpui::Action`, which does not
/// resolve when GPUI is consumed solely through this facade.
#[macro_export]
macro_rules! actions {
    ($namespace:path, [ $( $(#[$attr:meta])* $name:ident),* $(,)? ]) => {
        $(
            #[derive(
                ::std::clone::Clone,
                ::std::cmp::PartialEq,
                ::std::default::Default,
                ::std::fmt::Debug,
                $crate::Action
            )]
            #[action(namespace = $namespace)]
            $(#[$attr])*
            pub struct $name;
        )*
    };
    ([ $( $(#[$attr:meta])* $name:ident),* $(,)? ]) => {
        $(
            #[derive(
                ::std::clone::Clone,
                ::std::cmp::PartialEq,
                ::std::default::Default,
                ::std::fmt::Debug,
                $crate::Action
            )]
            $(#[$attr])*
            pub struct $name;
        )*
    };
}

// Public facade decision — 2026-09-08:
// GPUI Kit is the application-facing entry point. Users should depend on and
// import creso-kit without needing to know which GPUI crates implement it.
// Keep GPUI APIs available through the Kit root and preserve the published
// #[creso_kit::test] macro. Do not replace it with Rust's built-in #[test].
// Keep the existing gpui namespace re-export hidden for source compatibility;
// it is not the recommended application API. It names this crate rather than
// the GPUI crate: `creso_kit::gpui::Window` is still GPUI's `Window` through the
// glob below, and applications can alias the Kit as `gpui`
// (`extern crate creso_kit as gpui;`) so GPUI macro output resolves through the
// Kit. Pointing this at the GPUI crate would make
// that alias ambiguous (E0659) wherever `creso_kit::*` is glob-imported.
//
// With test-support, the glob below includes GPUI's test macro. Test modules
// should import their Kit types explicitly to avoid shadowing Rust's #[test].
pub use ::gpui::*;

// Kit-only consumers must keep facade-aware macro paths. `gpui_macros` is the
// `creso-kit-macros`, whose expansion names GPUI through this crate;
// GPUI's own `creso-kit-engine-macros` emits `::gpui::`.
pub use gpui_macros::{Action, IntoElement, test};

#[doc(hidden)]
pub use crate as gpui;

/// GPUI's prelude, with its derive macros resolved through the Kit.
///
/// GPUI's own prelude re-exports the derives from the GPUI crate, whose
/// expansion names `::gpui`; a crate that depends only on the Kit has no such
/// crate. The explicit re-exports below take precedence over the glob, so
/// `#[derive(IntoElement)]` after `use creso_kit::prelude::*;` uses the Kit's
/// facade-aware macro while the traits stay GPUI's.
pub mod prelude {
    pub use ::gpui::prelude::*;

    pub use crate::IntoElement;
}

/// UI integration testing: render real components in headless windows, dispatch
/// pointer and keyboard events, and assert state, focus, layout and callbacks.
/// Run tests with `#[creso_kit::test]`; use this module to interact with their UI.
#[cfg(feature = "test-support")]
pub mod test;

pub use ::gpui_base as base;
pub use ::gpui_platform as platform;

/// The styled component library.
///
/// ```no_run
/// use creso_kit::component::button::*;
/// use creso_kit::*;
///
/// struct Hello;
///
/// impl Render for Hello {
///     fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
///         div().child(Button::new("ok").primary().label("Let's Go!"))
///     }
/// }
///
/// fn main() {
///     // `Assets` bundles the icons components draw; without it they render blank.
///     creso_kit::application()
///         .with_assets(creso_kit::assets::Assets)
///         .run(|cx| {
///             creso_kit::init(cx);
///             creso_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Hello))
///                 .detach_and_log_err(cx);
///         });
/// }
/// ```
#[cfg(feature = "component")]
pub use ::gpui_component as component;

#[cfg(feature = "assets")]
pub use ::gpui_kit_assets as assets;

/// Open a window with a Base Root and return the window and application content.
/// Applications own quit/close actions and confirmation flows.
/// Call [`init`] before opening application windows.
/// The builder returns application content, not another Root.
///
/// Like [`App::open_window`], the window opens asynchronously: the returned
/// task resolves once it is open. Dropping a pending task cancels the
/// request, so `.detach()` it (or `.detach_and_log_err(cx)`) when nothing
/// needs the result. In an async context, call this inside `cx.update`.
pub fn open_window<V: Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<Result<(AnyWindowHandle, Entity<V>)>> {
    let built = std::rc::Rc::new(std::cell::RefCell::new(None));
    let window = cx.open_window(options, {
        let built = built.clone();
        move |window, cx| {
            let view = build(window, cx);
            *built.borrow_mut() = Some(view.clone());
            cx.new(|cx| base::Root::new(view, window, cx))
        }
    });
    cx.spawn(async move |_| {
        let window = window.await?;
        let view = built
            .borrow_mut()
            .take()
            .expect("open_window ran its build closure");
        Ok((window.into(), view))
    })
}

pub use platform::application;

/// Initializes every enabled layer. Call it once, before using anything else.
///
/// With the `component` feature (on by default) this is
/// `gpui_component::init`, which also initializes `creso-kit-base`; otherwise it
/// is `gpui_base::init`.
pub fn init(cx: &mut App) {
    #[cfg(feature = "component")]
    gpui_component::init(cx);
    #[cfg(not(feature = "component"))]
    gpui_base::init(cx);
}

/// Fluent UI test observation, inert unless `test-support` is enabled.
pub use gpui_base::TestSupportExt;
