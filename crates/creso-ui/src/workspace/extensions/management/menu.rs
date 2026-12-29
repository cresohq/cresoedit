//! Explicit sidebar actions. Opening an entry never starts a write.
use super::super::{CresoWorkspace, ExtensionSidebar, panel};
use crate::modals::ConfirmDialog;
use creso_extensions::protocol::{Action, Item, ItemKind};
use creso_kit::assets::IconName;
use creso_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    input::{Input, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
};
use creso_kit::{
    App, AppContext as _, Context, IntoElement, ParentElement as _, Styled as _, Window, div,
};

pub(in crate::workspace::extensions) fn new_folder(
    busy: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> Button {
    panel::icon_button(
        "extension-new-folder",
        IconName::FolderPlus,
        tr!("extensions.organize.new_book"),
    )
    .disabled(busy)
    .on_click(cx.listener(|ws, _, window, cx| {
        ask_title(ws, Name::Create(None, ItemKind::Folder), window, cx);
    }))
}

pub(in crate::workspace::extensions) fn move_notice(
    item: &Item,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(panel::message(
            &tr!("extensions.organize.moving", name = item.label),
            cx,
        ))
        .child(
            Button::new("cancel-document-move")
                .xsmall()
                .label(tr!("common.cancel"))
                .on_click(cx.listener(|ws, _, _, cx| {
                    ws.extensions.moving = None;
                    cx.notify();
                })),
        )
}

pub(in crate::workspace::extensions) fn actions(
    item: &Item,
    sidebar: &ExtensionSidebar,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement {
    let workspace = cx.weak_entity();
    let item = item.clone();
    let moving = sidebar.moving.is_some();
    let request = sidebar.request;
    panel::icon_button(
        "document-actions",
        IconName::Ellipsis,
        tr!("extensions.organize.actions"),
    )
    .disabled(sidebar.busy)
    .dropdown_menu_with_anchor(creso_kit::Anchor::TopRight, move |mut menu, _, _| {
        let entry = |label: &'static str,
                     action: fn(
            &mut CresoWorkspace,
            Item,
            &mut Window,
            &mut Context<'_, CresoWorkspace>,
        )| {
            let workspace = workspace.clone();
            let item = item.clone();
            PopupMenuItem::new(label).on_click(move |_, window, cx| {
                let _ = workspace.update(cx, |ws, cx| {
                    if ws.extensions.request == request && !ws.extensions.busy {
                        action(ws, item.clone(), window, cx);
                    }
                });
            })
        };
        if item.kind == ItemKind::Folder {
            if moving {
                menu = menu
                    .item(entry(
                        tr!("extensions.organize.move_here"),
                        |ws, folder, window, cx| {
                            if let Some(note) = ws.extensions.moving.clone() {
                                ws.request_extension(
                                    Action::move_document(note, folder.id),
                                    None,
                                    window,
                                    cx,
                                );
                            }
                        },
                    ))
                    .separator();
            }
            menu = menu
                .item(entry(
                    tr!("extensions.organize.new_note"),
                    |ws, folder, window, cx| {
                        ask_title(
                            ws,
                            Name::Create(Some(folder.id), ItemKind::Document),
                            window,
                            cx,
                        );
                    },
                ))
                .item(entry(
                    tr!("extensions.organize.new_sub"),
                    |ws, folder, window, cx| {
                        ask_title(
                            ws,
                            Name::Create(Some(folder.id), ItemKind::Folder),
                            window,
                            cx,
                        );
                    },
                ))
                .separator();
        } else {
            menu = menu.item(entry(
                tr!("extensions.organize.move"),
                |ws, note, window, cx| {
                    ws.extensions.moving = Some(note);
                    if !ws.extensions.query.is_empty() {
                        ws.extensions
                            .search
                            .update(cx, |input, cx| input.clean(window, cx));
                        ws.search_extension(String::new(), window, cx);
                    }
                    cx.notify();
                },
            ));
        }
        menu.item(entry(tr!("common.rename"), |ws, item, window, cx| {
            ask_title(ws, Name::Rename(item), window, cx);
        }))
        .separator()
        .item(entry(tr!("extensions.organize.trash"), confirm_trash))
    })
}

enum Name {
    Create(Option<String>, ItemKind),
    Rename(Item),
}

impl Name {
    fn title(&self) -> &'static str {
        match self {
            Self::Create(_, ItemKind::Document) => tr!("extensions.organize.new_note"),
            Self::Create(Some(_), _) => tr!("extensions.organize.new_sub"),
            Self::Create(None, _) => tr!("extensions.organize.new_book"),
            Self::Rename(_) => tr!("common.rename"),
        }
    }

    fn action(&self, value: &str) -> Option<Action> {
        let title = value.trim();
        if title.is_empty() || title.len() > 1024 || title.chars().any(char::is_control) {
            return None;
        }
        Some(match self {
            Self::Create(parent, kind) => Action::create(parent.clone(), *kind, title),
            Self::Rename(item) => Action::rename(item.clone(), title),
        })
    }
}

fn ask_title(
    ws: &CresoWorkspace,
    name: Name,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let input = cx.new(|cx| InputState::new(window, cx));
    if let Name::Rename(item) = &name {
        input.update(cx, |state, cx| {
            state.set_value(item.label.clone(), window, cx);
            state.set_selected_range(0..item.label.len(), cx);
        });
    }
    let workspace = cx.weak_entity();
    let request = ws.extensions.request;
    let field = input.clone();
    let title = name.title();
    let submit = std::rc::Rc::new(move |window: &mut Window, cx: &mut App| {
        let Some(action) = name.action(&field.read(cx).value()) else {
            return false;
        };
        let _ = workspace.update(cx, |ws, cx| {
            if ws.extensions.request == request {
                ws.request_extension(action, None, window, cx);
            }
        });
        true
    });
    let field = input.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let enter = submit.clone();
        let click = submit.clone();
        dialog
            .centered()
            .title(title)
            .child(Input::new(&field))
            .on_ok(move |_, window, cx| enter(window, cx))
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("cancel-name")
                            .label(tr!("common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("submit-name")
                            .primary()
                            .label(tr!("common.ok"))
                            .on_click(move |_, window, cx| {
                                if click(window, cx) {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
    });
    input.update(cx, |state, cx| state.focus(window, cx));
}

fn confirm_trash(
    ws: &mut CresoWorkspace,
    item: Item,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let mut prompt = ConfirmDialog::new(
        "trash-document",
        tr!("extensions.organize.confirm", name = item.label),
    );
    if item.kind == ItemKind::Folder {
        prompt = prompt.detail(tr!("extensions.organize.empty_only"));
    }
    let answer = prompt
        .secondary(tr!("common.cancel"))
        .danger(tr!("extensions.organize.trash"))
        .open(window, cx);
    let request = ws.extensions.request;
    cx.spawn_in(window, async move |this, cx| {
        if answer.await != Some(1) {
            return;
        }
        let _ = this.update_in(cx, |ws, window, cx| {
            if ws.extensions.request != request {
                return;
            }
            if let Some(provider) = ws.extensions.active_id()
                && let Some(id) = ws.extensions.tab_for(provider, &item.id)
                && super::has_pending_edits(ws, id, cx)
            {
                ws.extensions.error = Some(tr!("extensions.organize.save_first").into());
                cx.notify();
                return;
            }
            ws.request_extension(Action::trash(item), None, window, cx);
        });
    })
    .detach();
}
