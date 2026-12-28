//! Rendering of the Settings → Workspace Profiles editor.

use creso_core::workspace_profiles::WorkspaceProfile;
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::input::Input;
use creso_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use creso_kit::component::{ActiveTheme as _, Sizable as _};
use creso_kit::{
    Context, Div, IntoElement, ParentElement, Render, Styled, Window, div,
    prelude::FluentBuilder as _,
};

use super::editor::ProfileEditor;
use super::registry::{self, ProfilesLoad};

impl Render for ProfileEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        // The settings sidebar and padding take about 14 rem of the 52 rem card.
        let compact = window.viewport_size().width * 0.94 < window.rem_size() * 50.0;
        let theme = cx.theme();
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        let Some(registry) = registry::registry(cx) else {
            return div()
                .text_xs()
                .text_color(muted)
                .child(tr!("common.loading"));
        };
        match &registry.load {
            ProfilesLoad::Loading => {
                return div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr!("common.loading"));
            }
            ProfilesLoad::Failed(err) => {
                return div()
                    .text_xs()
                    .text_color(danger)
                    .child(tr!("app.shared.workspace_profiles_could_not_be_read", err));
            }
            ProfilesLoad::Loaded => {}
        }
        let profiles = registry.store.profiles().to_vec();
        let active = self.active_id(cx);
        let active_name = active
            .as_deref()
            .and_then(|id| profiles.iter().find(|p| p.id == id))
            .map(|p| p.name.clone());
        let scope = if self.root.is_some() {
            tr!("app.editor_view.this_project")
        } else {
            tr!("app.editor_view.this_window")
        };
        let current = active_name.map_or_else(
            || tr!("app.editor_view.no_profile_for_it_keeps_its", scope),
            |name| tr!("app.editor_view.profile_of", scope, name),
        );
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_sm().child(current))
            .child(self.render_create(compact, cx))
            .children(
                self.error
                    .clone()
                    .map(|err| div().text_xs().text_color(danger).child(err)),
            )
            .child(self.render_list(&profiles, active.as_deref(), compact, cx))
    }
}

impl ProfileEditor {
    fn render_create(&self, compact: bool, cx: &Context<'_, Self>) -> Div {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(div().flex_1().child(Input::new(&self.new_name).small()))
            .child(
                Button::new("profile-create")
                    .small()
                    .primary()
                    .label(if compact {
                        tr!("app.editor_view.save_profile")
                    } else {
                        tr!("app.editor_view.save_current_setup_as_profile")
                    })
                    .tooltip(tr!("app.editor_view.save_the_current_setup_as_a"))
                    .on_click(cx.listener(|editor, _, window, cx| editor.create(window, cx))),
            )
    }

    fn render_list(
        &self,
        profiles: &[WorkspaceProfile],
        active: Option<&str>,
        compact: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let mut list = div().flex().flex_col().gap_1();
        if profiles.is_empty() {
            return list.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr!("app.editor_view.no_profiles_yet_arrange_the_panels")),
            );
        }
        for (index, profile) in profiles.iter().enumerate() {
            let is_active = active == Some(profile.id.as_str());
            let row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_2p5()
                .py_1()
                .rounded_md()
                .bg(if is_active {
                    theme.secondary
                } else {
                    theme.sidebar
                });
            let row = match &self.rename {
                Some(form) if form.id == profile.id => row
                    .child(div().flex_1().child(Input::new(&form.input).small()))
                    .child(
                        Button::new(("profile-rename-save", index))
                            .small()
                            .primary()
                            .label(tr!("common.save"))
                            .on_click(cx.listener(|editor, _, _, cx| editor.finish_rename(cx))),
                    )
                    .child(
                        Button::new(("profile-rename-cancel", index))
                            .small()
                            .ghost()
                            .label(tr!("common.cancel"))
                            .on_click(cx.listener(|editor, _, _, cx| editor.cancel_rename(cx))),
                    ),
                _ => self.render_row(row, index, profile, is_active, compact, cx),
            };
            list = list.child(row);
        }
        list.when(active.is_some(), |list| {
            list.child(
                div().pt_1().child(
                    Button::new("profile-none")
                        .small()
                        .ghost()
                        .label(tr!("app.editor_view.use_no_profile"))
                        .on_click(cx.listener(|editor, _, window, cx| {
                            editor.switch(None, window, cx);
                        })),
                ),
            )
        })
    }

    fn render_row(
        &self,
        row: Div,
        index: usize,
        profile: &WorkspaceProfile,
        is_active: bool,
        compact: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let confirming = self.confirm_remove.as_deref() == Some(profile.id.as_str());
        let switch_id = profile.id.clone();
        let remove_id = profile.id.clone();
        let row = row
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .child(profile.name.clone()),
            )
            .when(is_active && !(compact && confirming), |row| {
                row.child(
                    div()
                        .text_xs()
                        .text_color(theme.primary)
                        .child(tr!("app.editor_view.active")),
                )
            });
        if compact && confirming {
            return row
                .child(
                    Button::new(("profile-confirm", index))
                        .small()
                        .danger()
                        .label(tr!("common.remove"))
                        .on_click(
                            cx.listener(move |editor, _, _, cx| editor.remove(&remove_id, cx)),
                        ),
                )
                .child(
                    Button::new(("profile-cancel", index))
                        .small()
                        .ghost()
                        .label(tr!("common.cancel"))
                        .on_click(cx.listener(|editor, _, _, cx| {
                            editor.confirm_remove = None;
                            cx.notify();
                        })),
                );
        }
        let row = row.child(
            Button::new(("profile-switch", index))
                .small()
                .ghost()
                .label(if is_active {
                    tr!("app.editor_view.reapply")
                } else {
                    tr!("app.editor_view.use")
                })
                .on_click(cx.listener(move |editor, _, window, cx| {
                    editor.switch(Some(&switch_id), window, cx);
                })),
        );
        if compact {
            return row.child(Self::more_actions(index, profile.clone(), cx));
        }
        let update_id = profile.id.clone();
        let renamed = profile.clone();
        row.child(
            Button::new(("profile-update", index))
                .small()
                .ghost()
                .label(tr!("app.editor_view.update_from_current"))
                .on_click(cx.listener(move |editor, _, _, cx| {
                    editor.update_from_current(&update_id, cx);
                })),
        )
        .child(
            Button::new(("profile-rename", index))
                .small()
                .ghost()
                .label(tr!("common.rename"))
                .on_click(cx.listener(move |editor, _, window, cx| {
                    editor.start_rename(&renamed, window, cx);
                })),
        )
        .child(
            Button::new(("profile-remove", index))
                .small()
                .ghost()
                .label(if confirming {
                    tr!("app.editor_view.click_again_to_remove")
                } else {
                    tr!("common.remove")
                })
                .on_click(cx.listener(move |editor, _, _, cx| editor.remove(&remove_id, cx))),
        )
    }

    fn more_actions(
        index: usize,
        profile: WorkspaceProfile,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let editor = cx.weak_entity();
        Button::new(("profile-more", index))
            .small()
            .ghost()
            .label(tr!("app.editor_view.more"))
            .dropdown_menu(move |menu, _, _| {
                let update = editor.clone();
                let rename = editor.clone();
                let remove = editor.clone();
                let update_id = profile.id.clone();
                let renamed = profile.clone();
                let remove_id = profile.id.clone();
                menu.item(
                    PopupMenuItem::new(tr!("app.editor_view.update_from_current")).on_click(
                        move |_, _, cx| {
                            let _ = update.update(cx, |editor, cx| {
                                editor.update_from_current(&update_id, cx);
                            });
                        },
                    ),
                )
                .item(
                    PopupMenuItem::new(tr!("common.rename")).on_click(move |_, window, cx| {
                        let _ = rename
                            .update(cx, |editor, cx| editor.start_rename(&renamed, window, cx));
                    }),
                )
                .item(PopupMenuItem::new(tr!("app.editor_view.remove")).on_click(
                    move |_, _, cx| {
                        let _ = remove.update(cx, |editor, cx| editor.remove(&remove_id, cx));
                    },
                ))
            })
    }
}
