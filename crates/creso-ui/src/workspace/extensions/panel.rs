use creso_extensions::protocol::{Action, Item, ItemKind};
use creso_kit::assets::IconName;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::input::Input;
use creso_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use creso_kit::{
    Context, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, Window, div, px, rems,
};

use crate::sidebar::depth_indent_rems;

use super::{ConnectionView, CresoWorkspace, ExtensionList};

impl CresoWorkspace {
    fn render_extensions_header(&self, cx: &Context<'_, Self>) -> Div {
        let discovering = self.extensions.discovering;
        header(tr!("extensions.panel.extensions"))
            .children(super::store::update_ui::render_update_all_button(self, cx))
            .child(
                icon_button(
                    "extensions-reload",
                    IconName::RefreshCw,
                    tr!("extensions.panel.refresh_extensions"),
                )
                .disabled(discovering)
                .on_click(cx.listener(|ws, _, window, cx| {
                    ws.reload_extensions(window, cx);
                    ws.refresh_addon_catalog(window, cx);
                })),
            )
    }

    pub(crate) fn render_extensions_panel(&self, cx: &Context<'_, Self>) -> Div {
        let state = &self.extensions;
        let header = self.render_extensions_header(cx);
        let filter = self.addon_filter(cx);
        let (addons, has_addons) = self.render_addons(&filter, cx);
        let mut list = scroll_list("extensions-catalog").child(addons);
        if let Some(error) = &state.discovery_error {
            list = list.child(message(error, cx));
        }
        let mut local = state
            .catalog
            .extensions
            .iter()
            .filter(|extension| self.native_addon_matches(&extension.name, &extension.id, &filter))
            .peekable();
        let has_local = local.peek().is_some();
        list = list.children(local.map(|extension| {
            let name = extension.name.clone();
            let extension = extension.clone();
            let open = Button::new(format!("extension-package-{}", extension.id))
                .label(tr!("extensions.shared.open"))
                .small()
                .on_click(cx.listener(move |ws, _, window, cx| {
                    ws.select_extension(&extension, window, cx);
                }));
            extension_row(
                name,
                Some(tr!("extensions.shared.installed")),
                message(NATIVE_EXTENSION_PERMISSIONS.text(), cx),
                open,
                cx,
            )
        }));
        list = list.children(state.catalog.errors.iter().map(|error| message(error, cx)));
        let languages = self.render_language_extensions(&filter, cx);
        if !filter.trim().is_empty() && !has_addons && !has_local && languages.is_none() {
            list = list.child(message(tr!("extensions.panel.no_matching_extensions"), cx));
        }
        list = list.children(languages);
        panel()
            .child(header)
            .child(self.render_addon_search())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        Button::new("extensions-import")
                            .label(tr!("extensions.panel.install_zip"))
                            .small()
                            .on_click(cx.listener(|_, _, window, cx| {
                                super::store::import_addon(window, cx, false);
                            })),
                    )
                    .child(
                        Button::new("extensions-import-native")
                            .label(tr!("extensions.panel.install_trusted_native_zip"))
                            .small()
                            .on_click(cx.listener(|_, _, window, cx| {
                                super::store::import_addon(window, cx, true);
                            })),
                    )
                    .child(
                        Button::new("extensions-install-url")
                            .label(tr!("extensions.panel.install_from_url"))
                            .small()
                            .on_click(cx.listener(|ws, _, window, cx| {
                                super::store::toggle_url_field(ws, window, cx);
                            })),
                    )
                    .child(
                        Button::new("extensions-load-folder")
                            .label(tr!("extensions.panel.load_extension_folder"))
                            .small()
                            .on_click(cx.listener(|_, _, window, cx| {
                                super::store::load_extension_folder(window, cx);
                            })),
                    )
                    .child(
                        Button::new("extensions-open-folder")
                            .label(tr!("extensions.panel.open_extensions_folder"))
                            .small()
                            .on_click(cx.listener(|_, _, window, cx| {
                                Self::open_extensions_folder(window, cx);
                            })),
                    ),
            )
            .children(super::store::render_url_field(self, cx))
            .child(list)
    }

    pub(crate) fn render_extension_panel(&self, cx: &Context<'_, Self>) -> Div {
        let state = &self.extensions;
        let Some(extension) = state.active_extension() else {
            return panel();
        };
        let mut heading = header(&extension.name).child(
            icon_button(
                "extension-refresh",
                IconName::RefreshCw,
                tr!("common.refresh"),
            )
            .disabled(state.busy)
            .on_click(
                cx.listener(|ws, _, window, cx| ws.list_extension_items(None, 1, window, cx)),
            ),
        );
        let managing =
            extension.document_management && state.connection_view == ConnectionView::Content;
        if managing && state.query.is_empty() {
            heading = heading.child(super::management::new_folder(state.busy, cx));
        }
        if extension.credential_help.is_some() {
            heading = heading.child(
                icon_button(
                    "extension-credentials",
                    IconName::KeyRound,
                    tr!("extensions.panel.connection_settings"),
                )
                .disabled(state.busy)
                .on_click(cx.listener(|ws, _, window, cx| {
                    ws.extensions.connection_view = match ws.extensions.connection_view {
                        ConnectionView::Content => ConnectionView::Setup,
                        ConnectionView::Setup => ConnectionView::Content,
                        ConnectionView::Required => ConnectionView::Required,
                    };
                    ws.extensions
                        .secret
                        .update(cx, |input, cx| input.clean(window, cx));
                    cx.notify();
                })),
            );
        }
        let mut content = panel().child(heading);
        if let Some(error) = &state.error {
            content = content.child(message(error, cx));
        }
        if let Some(help) = &extension.credential_help
            && state.connection_view != ConnectionView::Content
        {
            return content.child(self.render_extension_connection(help, cx));
        }
        if extension.search_placeholder.is_some() {
            content = content.child(self.render_extension_search(cx));
        }

        let searching = !state.query.is_empty();
        if let Some(item) = &state.moving {
            content = content.child(super::management::move_notice(item, cx));
        }
        let listing = if searching {
            &state.search_results
        } else {
            &state.root
        };
        let mut list = scroll_list("extension-list").child(self.render_extension_branch(
            listing,
            &mut Vec::new(),
            managing,
            cx,
        ));
        if state.busy {
            list = list.child(message(tr!("common.loading"), cx));
        } else if listing.items.is_empty() && state.error.is_none() {
            list = list.child(message(
                if searching {
                    tr!("extensions.panel.no_results")
                } else {
                    tr!("extensions.panel.no_items")
                },
                cx,
            ));
        }
        content.child(list)
    }

    fn render_extension_search(&self, cx: &Context<'_, Self>) -> Div {
        let state = &self.extensions;
        let mut search = div().flex().items_center().gap_1().child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .child(Input::new(&state.search).disabled(state.busy)),
        );
        if !state.query.is_empty() {
            search = search.child(
                icon_button(
                    "extension-clear-search",
                    IconName::CircleX,
                    tr!("extensions.panel.clear_search"),
                )
                .disabled(state.busy)
                .on_click(cx.listener(|ws, _, window, cx| {
                    ws.extensions
                        .search
                        .update(cx, |input, cx| input.clean(window, cx));
                    ws.search_extension(String::new(), window, cx);
                })),
            );
        }

        search
    }

    fn render_extension_branch<'a>(
        &'a self,
        listing: &'a ExtensionList,
        parents: &mut Vec<&'a str>,
        managing: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let depth = parents.len();
        let mut branch = div().flex().flex_col();
        if depth > 0 && listing.items.is_empty() && !listing.has_more {
            branch = branch.child(
                div()
                    .pl(depth_indent_rems(depth))
                    .child(message(tr!("extensions.panel.no_items"), cx)),
            );
        }
        for (index, item) in listing.items.iter().enumerate() {
            let folder = match item.kind {
                ItemKind::Folder if parents.contains(&item.id.as_str()) => continue,
                ItemKind::Folder => self.extensions.folders.get(&item.id),
                // Documents, and kinds of newer SDK versions, open as documents.
                _ => None,
            };
            let expanded = folder.filter(|folder| folder.expanded);
            let mut row = div()
                .flex()
                .items_center()
                .child(self.render_extension_item(item, depth, expanded.is_some(), cx));
            if managing {
                row = row.child(super::management::actions(item, &self.extensions, cx));
            }
            let mut node = div().id(("extension-node", index)).child(row);
            if let Some(folder) = expanded {
                parents.push(&item.id);
                node =
                    node.child(self.render_extension_branch(&folder.list, parents, managing, cx));
                parents.pop();
            }
            branch = branch.child(node);
        }
        if listing.has_more {
            let parent = parents.last().map(|id| (*id).to_owned());
            let page = listing.page.saturating_add(1);
            branch = branch.child(
                div().pl(depth_indent_rems(depth)).child(
                    Button::new("extension-next-page")
                        .ghost()
                        .xsmall()
                        .label(tr!("extensions.panel.load_more"))
                        .disabled(self.extensions.busy)
                        .on_click(cx.listener(move |ws, _, window, cx| {
                            ws.list_extension_items(parent.clone(), page, window, cx);
                        })),
                ),
            );
        }
        branch
    }

    fn render_extension_connection(&self, help: &str, cx: &Context<'_, Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(message(help, cx))
            .child(Input::new(&self.extensions.secret).disabled(self.extensions.busy))
            .child(
                Button::new("extension-connect")
                    .small()
                    .label(if self.extensions.busy {
                        tr!("extensions.panel.connecting")
                    } else {
                        tr!("extensions.panel.connect")
                    })
                    .disabled(self.extensions.busy)
                    .on_click(cx.listener(|ws, _, window, cx| ws.connect_extension(window, cx))),
            )
    }

    fn connect_extension(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let secret = self.extensions.secret.read(cx).value().trim().to_owned();
        if secret.is_empty() {
            self.extensions.error =
                Some(tr!("extensions.panel.enter_an_authorization_token").into());
            cx.notify();
            return;
        }
        self.extensions.query.clear();
        self.extensions.search_results = ExtensionList::default();
        self.extensions.connection_view = ConnectionView::Setup;
        self.extensions
            .search
            .update(cx, |input, cx| input.clean(window, cx));
        let action = Action::list(None, String::new(), 1);
        self.request_extension(action, Some(secret), window, cx);
    }

    fn render_extension_item(
        &self,
        item: &Item,
        depth: usize,
        expanded: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let hover = theme.sidebar_accent;
        let is_folder = matches!(item.kind, ItemKind::Folder);
        let active = !is_folder
            && self
                .active_focused_doc_id()
                .and_then(|id| self.extensions.documents.get(&id))
                .is_some_and(|source| {
                    source.item_id == item.id
                        && Some(&source.extension_id) == self.extensions.active.as_ref()
                });
        let icon = match (item.kind, expanded) {
            (ItemKind::Folder, true) => IconName::FolderOpen,
            (ItemKind::Folder, false) => IconName::Folder,
            _ => IconName::FileText,
        };
        let disclosure = div()
            .w(rems(0.875))
            .flex_shrink_0()
            .children(is_folder.then(|| {
                Icon::new(if expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .xsmall()
            }));
        let id = item.id.clone();
        let row = div()
            .id("extension-item")
            .flex_1()
            .min_w(px(0.0))
            .relative()
            .flex()
            .items_center()
            .gap_1p5()
            .pl(depth_indent_rems(depth))
            .pr_1()
            .py_0p5()
            .rounded_sm()
            .text_color(theme.foreground)
            .bg(if active {
                theme.secondary
            } else {
                theme.sidebar
            })
            .hover(move |style| style.bg(hover))
            .cursor_pointer()
            .on_click(cx.listener(move |ws, _, window, cx| {
                if is_folder {
                    ws.toggle_extension_folder(&id, window, cx);
                } else {
                    ws.open_extension_item(&id, window, cx);
                }
            }));
        Self::attach_indent_guides(row, depth, theme.border.opacity(0.65))
            .child(disclosure)
            .child(div().flex_shrink_0().child(Icon::new(icon).xsmall()))
            .child(
                div()
                    .min_w(px(0.0))
                    .truncate()
                    .text_xs()
                    .line_height(rems(1.0))
                    .child(item.label.clone()),
            )
    }
}

pub(super) fn panel() -> Div {
    div().flex().flex_col().flex_1().min_h(px(0.0)).gap_2()
}

pub(super) fn header(title: &str) -> Div {
    div().flex().items_center().gap_1().child(
        div()
            .flex_1()
            .min_w(px(0.0))
            .truncate()
            .text_sm()
            .child(title.to_owned()),
    )
}

pub(super) fn scroll_list(id: &'static str) -> impl ParentElement + IntoElement {
    div()
        .id(id)
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .gap_0p5()
}

pub(super) fn icon_button(id: &'static str, icon: IconName, tooltip: &'static str) -> Button {
    Button::new(id)
        .icon(Icon::new(icon))
        .tooltip(tooltip)
        .ghost()
        .xsmall()
}

pub(super) const NATIVE_EXTENSION_PERMISSIONS: creso_i18n::Key =
    tr_key!("extensions.panel.native_extension_runs_with_your_user");

pub(super) fn extension_row(
    name: String,
    status: Option<&str>,
    details: Div,
    actions: impl IntoElement,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .border_b_1()
        .border_color(cx.theme().border)
        .py_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_sm()
                        .text_color(cx.theme().foreground)
                        .child(name),
                )
                .children(status.map(|status| message(status, cx)))
                .child(actions),
        )
        .child(details)
}

pub(super) fn message(text: &str, cx: &Context<'_, CresoWorkspace>) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text.to_owned())
}
