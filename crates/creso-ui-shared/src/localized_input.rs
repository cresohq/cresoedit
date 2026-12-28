//! Input placeholders that follow the interface language while the app runs.
//!
//! An input keeps the placeholder it was created with, and many inputs live as long as their
//! window. The ones created with [`LocalizedPlaceholder`] are listed here, so choosing another
//! language can set their placeholder again.

use std::rc::Rc;

use creso_kit::component::input::{InputState, TextareaState};
use creso_kit::{AnyWeakEntity, App, BorrowAppContext as _, Context, Global, SharedString, Window};

struct LocalizedInput {
    input: AnyWeakEntity,
    refresh: Rc<dyn Fn(&mut App)>,
}

#[derive(Default)]
struct LocalizedInputs(Vec<LocalizedInput>);

impl Global for LocalizedInputs {}

/// Sets a placeholder that changes with the interface language.
pub trait LocalizedPlaceholder: Sized + 'static {
    /// Uses `text` as the placeholder, and asks it again after the language changed.
    #[must_use]
    fn localized_placeholder<T: Into<SharedString>>(
        self,
        text: impl Fn() -> T + 'static,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> Self;
}

macro_rules! localized_placeholder {
    ($($state:ty),*) => {$(
        impl LocalizedPlaceholder for $state {
            fn localized_placeholder<T: Into<SharedString>>(
                self,
                text: impl Fn() -> T + 'static,
                window: &Window,
                cx: &mut Context<'_, Self>,
            ) -> Self {
                let state = self.placeholder(text());
                let input = cx.weak_entity();
                let window = window.window_handle();
                let listed = LocalizedInput {
                    input: input.clone().into(),
                    refresh: Rc::new(move |cx| {
                        let refreshed = window.update(cx, |_, window, cx| {
                            input.update(cx, |input, cx| input.set_placeholder(text(), window, cx))
                        });
                        if !matches!(refreshed, Ok(Ok(()))) {
                            tracing::debug!("An input closed before its placeholder changed");
                        }
                    }),
                };
                let inputs = &mut cx.default_global::<LocalizedInputs>().0;
                inputs.retain(|listed| listed.input.is_upgradable());
                inputs.push(listed);
                state
            }
        }
    )*};
}

localized_placeholder!(InputState, TextareaState);

/// Sets the placeholders of all open inputs again, once the current update is done.
pub fn refresh_placeholders(cx: &mut App) {
    cx.defer(|cx| {
        if !cx.has_global::<LocalizedInputs>() {
            return;
        }
        let refreshes: Vec<_> = cx.update_global(|inputs: &mut LocalizedInputs, _| {
            inputs.0.retain(|listed| listed.input.is_upgradable());
            inputs
                .0
                .iter()
                .map(|listed| listed.refresh.clone())
                .collect()
        });
        for refresh in refreshes {
            refresh(cx);
        }
    });
}
