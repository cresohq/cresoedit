use creso_core::prompt_skills::PromptSkillError;
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
use gpui_kit::component::{
    ActiveTheme, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputState, Textarea, TextareaState},
};
use gpui_kit::{
    AppContext, Context, Div, Entity, FontWeight, ParentElement, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::section::settings_names_match;
use super::{SettingsCategory, SettingsModalState, settings_query_matches};
use crate::{modals::ActiveModal, workspace::CresoWorkspace};

#[derive(Default)]
pub(crate) struct SkillSettings {
    editor: Option<SkillEditor>,
    pub(crate) return_to_chat: bool,
}

struct SkillEditor {
    original: Option<(String, String)>,
    name: Entity<InputState>,
    text: Entity<TextareaState>,
    error: Option<PromptSkillError>,
    confirm_delete: bool,
}

impl CresoWorkspace {
    pub(crate) fn open_skills_settings(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.open_settings_modal(window, cx);
        self.set_settings_category(SettingsCategory::Skills, window, cx);
    }

    pub(crate) fn create_skill_from_chat(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.open_settings_modal(window, cx);
        self.open_skill_editor(name, None, window, cx);
        if let Some(ActiveModal::Settings(settings)) = &mut self.modal.active {
            settings.skills.return_to_chat = true;
        }
    }

    fn open_skill_editor(
        &mut self,
        name: &str,
        original: Option<(String, String)>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.set_settings_category(SettingsCategory::Skills, window, cx);
        let Some(ActiveModal::Settings(settings)) = &mut self.modal.active else {
            return;
        };
        let text = original.as_ref().map_or("", |(_, text)| text.as_str());
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("review")
                .default_value(name.to_owned())
        });
        let text_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 7)
                .localized_placeholder(
                    || tr!("settings.skills.enter_the_text_to_insert_into"),
                    window,
                    cx,
                )
                .default_value(text.to_owned())
        });
        if name.is_empty() {
            name_input.update(cx, |input, cx| input.focus(window, cx));
        } else {
            text_input.update(cx, |input, cx| input.focus(window, cx));
        }
        settings.skills.editor = Some(SkillEditor {
            original,
            name: name_input,
            text: text_input,
            error: None,
            confirm_delete: false,
        });
        cx.notify();
    }

    fn finish_skill_edit(&mut self, delete: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(ActiveModal::Settings(settings)) = &mut self.modal.active else {
            return;
        };
        let Some(editor) = &mut settings.skills.editor else {
            return;
        };
        let original = editor
            .original
            .as_ref()
            .map(|(name, text)| (name.as_str(), text.as_str()));
        let result = if delete {
            let Some((name, text)) = original else {
                return;
            };
            if !editor.confirm_delete {
                editor.confirm_delete = true;
                cx.notify();
                return;
            }
            self.config.prompt_skills.remove(name, text)
        } else {
            let name = editor.name.read(cx).value();
            let text = editor.text.read(cx).value().to_string();
            self.config.prompt_skills.save(&name, text, original)
        };
        match result {
            Ok(()) => {
                settings.skills.editor = None;
                settings.focus_handle.focus(window, cx);
                self.persist_config_async(cx);
            }
            Err(error) => editor.error = Some(error),
        }
        cx.notify();
    }

    pub(super) fn render_settings_skills(
        &self,
        settings: &SettingsModalState,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let query = query
            .strip_prefix("/skill ")
            .or_else(|| query.strip_prefix('/'))
            .unwrap_or(query);
        let show_all = settings_names_match(query, &[tr_key!("settings.skills.chat_skills")])
            || settings_query_matches(query, &["/skill", "snippets", "saved prompts"]);
        let skills: Vec<_> = self
            .config
            .prompt_skills
            .iter()
            .filter(|&skill| show_all || settings_query_matches(query, &<[&str; 2]>::from(skill)))
            .collect();
        if !show_all && skills.is_empty() {
            return None;
        }

        let theme = cx.theme();
        let button = Button::new("settings-new-skill")
            .small()
            .primary()
            .label(tr!("settings.skills.new_skill"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_skill_editor("", None, window, cx);
            }));
        let rows = skills
            .iter()
            .map(|&(name, text)| Self::render_skill_row(name, text, cx));
        Some(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(tr!("settings.skills.chat_skills")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(tr!("settings.skills.type_in_chat_to_see_saved")),
                                ),
                        )
                        .when(settings.skills.editor.is_none(), |row| {
                            row.child(div().flex_shrink_0().child(button))
                        }),
                )
                .children(
                    settings
                        .skills
                        .editor
                        .as_ref()
                        .map(|editor| Self::render_skill_editor(editor, cx)),
                )
                .when(
                    skills.is_empty() && settings.skills.editor.is_none(),
                    |page| {
                        page.child(
                            div()
                                .p_3()
                                .rounded_md()
                                .bg(theme.sidebar)
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(tr!("settings.skills.no_skills_yet_you_can_also")),
                        )
                    },
                )
                .when(settings.skills.editor.is_none(), |page| {
                    page.child(div().flex().flex_col().gap_2().children(rows))
                }),
        )
    }

    fn render_skill_row(name: &str, text: &str, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let name = name.to_owned();
        let preview = text
            .trim()
            .lines()
            .next()
            .unwrap_or_default()
            .trim()
            .to_owned();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3()
            .py_2()
            .rounded_md()
            .bg(theme.sidebar)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_family(theme.mono_font_family.clone())
                            .truncate()
                            .child(format!("/{name}")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .truncate()
                            .child(preview),
                    ),
            )
            .child(
                div().flex_shrink_0().child(
                    Button::new(format!("settings-edit-skill-{name}"))
                        .small()
                        .label(tr!("common.edit"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let Some((_, text)) = this
                                .config
                                .prompt_skills
                                .iter()
                                .find(|(key, _)| *key == name)
                            else {
                                return;
                            };
                            let original = Some((name.clone(), text.to_owned()));
                            this.open_skill_editor(&name, original, window, cx);
                        })),
                ),
            )
    }

    fn render_skill_editor(editor: &SkillEditor, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let editing = editor.original.is_some();
        let cancel = Button::new("settings-skill-cancel")
            .small()
            .label(tr!("common.cancel"))
            .on_click(cx.listener(|this, _, window, cx| {
                if let Some(ActiveModal::Settings(settings)) = &mut this.modal.active {
                    settings.skills.editor = None;
                    settings.focus_handle.focus(window, cx);
                    cx.notify();
                }
            }));
        let save = Button::new("settings-skill-save")
            .small()
            .primary()
            .label(tr!("settings.skills.save_skill"))
            .on_click(cx.listener(|this, _, window, cx| this.finish_skill_edit(false, window, cx)));
        let delete = Button::new("settings-skill-delete")
            .small()
            .danger()
            .label(if editor.confirm_delete {
                tr!("settings.skills.confirm_deletion")
            } else {
                tr!("common.delete")
            })
            .on_click(cx.listener(|this, _, window, cx| this.finish_skill_edit(true, window, cx)));
        let title = if editing {
            tr!("settings.skills.edit_skill")
        } else {
            tr!("settings.skills.new_skill")
        };

        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr!("settings.skills.command_name")),
            )
            .child(Input::new(&editor.name))
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr!("settings.skills.text_to_insert")),
            )
            .child(Textarea::new(&editor.text))
            .children(editor.error.map(|err| {
                div()
                    .text_xs()
                    .text_color(theme.danger)
                    .child(err.to_string())
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .when(editing, |row| row.child(delete))
                    .child(div().flex_1())
                    .child(cancel)
                    .child(save),
            )
    }
}
