//! Dropdown menus that list the known models of a provider.

use std::path::Path;
use std::rc::Rc;

use creso_agents::ProviderId;
use creso_kit::component::menu::PopupMenu;
use creso_kit::{App, Context, Window};

use crate::chats;

/// Fills a dropdown menu with `fill` and fetches `provider`'s list if needed. A menu opened while
/// the list is loading is filled again once it arrives, as a menu builds its items only on open.
pub fn live_catalog_menu<F>(
    menu: PopupMenu,
    provider: Option<ProviderId>,
    window: &Window,
    cx: &mut Context<'_, PopupMenu>,
    fill: &Rc<F>,
) -> PopupMenu
where
    F: Fn(PopupMenu, &mut Context<'_, PopupMenu>) -> PopupMenu + 'static,
{
    live_catalog_menu_at(Path::new(""), menu, provider, window, cx, fill)
}

/// Like [`live_catalog_menu`], for the computer the project at `project` is on.
pub fn live_catalog_menu_at<F>(
    project: &Path,
    menu: PopupMenu,
    provider: Option<ProviderId>,
    window: &Window,
    cx: &mut Context<'_, PopupMenu>,
    fill: &Rc<F>,
) -> PopupMenu
where
    F: Fn(PopupMenu, &mut Context<'_, PopupMenu>) -> PopupMenu + 'static,
{
    let Some(provider) = provider else {
        return fill(menu, cx);
    };
    chats::load_models_at(project, provider, cx);
    known_at(project, menu, provider, window, cx, fill)
}

/// Like [`live_catalog_menu`], but never fetches the list: it only waits for one that is already
/// loading.
pub fn known_catalog_menu<F>(
    menu: PopupMenu,
    provider: ProviderId,
    window: &Window,
    cx: &mut Context<'_, PopupMenu>,
    fill: &Rc<F>,
) -> PopupMenu
where
    F: Fn(PopupMenu, &mut Context<'_, PopupMenu>) -> PopupMenu + 'static,
{
    known_at(Path::new(""), menu, provider, window, cx, fill)
}

fn known_at<F>(
    project: &Path,
    menu: PopupMenu,
    provider: ProviderId,
    window: &Window,
    cx: &mut Context<'_, PopupMenu>,
    fill: &Rc<F>,
) -> PopupMenu
where
    F: Fn(PopupMenu, &mut Context<'_, PopupMenu>) -> PopupMenu + 'static,
{
    if chats::at(project, cx).models_loading(provider) {
        let open_menu = cx.weak_entity();
        let window = window.window_handle();
        let fill = Rc::clone(fill);
        let refill = move |cx: &mut App| {
            // The menu or its window may be closed by now.
            let _ = window.update(cx, |_, window, cx| {
                let _ = open_menu.update(cx, |menu, cx| {
                    menu.rebuild(window, cx, |menu, _, cx| fill(menu, cx));
                });
            });
        };
        chats::when_models_settled_at(project, provider, cx, refill);
    }
    fill(menu, cx)
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use creso_agents::{ModelInfo, ProbedModels, ProviderId};
    use creso_kit::base::test_support::find;
    use creso_kit::component::menu::{PopupMenu, PopupMenuItem};
    use creso_kit::{
        Context, ElementId, Entity, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, VisualTestContext, Window, div,
    };

    use super::live_catalog_menu;
    use crate::chats;
    use crate::here::AppChats as _;
    use creso_chats::model_catalog::{ModelCatalog, ModelFetch};

    const PROVIDER: ProviderId = ProviderId::Codex;

    struct MenuHost(Entity<PopupMenu>);

    impl Render for MenuHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
            div().flex().items_start().child(self.0.clone())
        }
    }

    fn drawn_items(cx: &mut VisualTestContext) -> usize {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.update(|window, _| {
            (0..10_usize)
                .take_while(|ix| find(window, &[], &ElementId::from(*ix)).is_some())
                .count()
        })
    }

    #[creso_kit::test]
    fn an_open_menu_shows_the_models_once_they_are_loaded(cx: &mut TestAppContext) {
        cx.update(creso_kit::init);
        cx.update(crate::link::connect_here);
        cx.update(|cx| ModelCatalog::set(PROVIDER, ModelFetch::Loading, &mut cx.chats()));
        let (_, cx) = cx.add_window_view(|window, cx| {
            MenuHost(PopupMenu::build(window, cx, |menu, window, cx| {
                let fill = Rc::new(|menu: PopupMenu, cx: &mut Context<'_, PopupMenu>| {
                    let choices = chats::model_menu(PROVIDER, cx).choices;
                    choices
                        .into_iter()
                        .fold(menu.item(PopupMenuItem::new("Default")), |menu, choice| {
                            menu.item(PopupMenuItem::new(choice.label))
                        })
                });
                live_catalog_menu(menu, Some(PROVIDER), window, cx, &fill)
            }))
        });
        assert_eq!(drawn_items(cx), 1, "only the default while loading");

        let models = ["a", "b"].map(|id| ModelInfo {
            id: id.to_owned(),
            display_name: id.to_owned(),
            description: None,
            is_default: false,
            efforts: Vec::new(),
            default_effort: None,
        });
        let probed = ProbedModels {
            models: models.to_vec(),
            thought_options: Vec::new(),
        };
        // Outside of a window update, like the task that fetches the list.
        TestAppContext::update(cx, |cx| {
            ModelCatalog::set(PROVIDER, ModelFetch::Ready(probed), &mut cx.chats());
        });
        assert_eq!(drawn_items(cx), 3, "the open menu lists the loaded models");
    }
}
