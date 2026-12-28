use creso_kit::Entity;
use creso_kit::component::text::{TextView, TextViewState};
use creso_kit::{App, WeakEntity, Window};

use creso_ui_shared::selectable_markdown::{self, MarkdownActions};

use crate::agent_panel::open_agent_markdown_link;
use crate::workspace::CresoWorkspace;

pub(crate) fn markdown_actions(workspace: &WeakEntity<CresoWorkspace>) -> MarkdownActions {
    let (open_link, copied) = callbacks(workspace);
    MarkdownActions::new(open_link, copied)
}

fn callbacks(
    workspace: &WeakEntity<CresoWorkspace>,
) -> (
    impl Fn(&str, &mut Window, &mut App) + Send + Sync + 'static,
    impl Fn(&mut App) + Clone + Send + Sync + 'static,
) {
    let links = workspace.clone();
    let notices = workspace.clone();
    (
        move |url, window, cx| open_agent_markdown_link(&links, url, window, cx),
        move |cx| {
            let _ = notices.update(cx, |workspace, cx| {
                workspace.set_info(tr!("app.selectable_markdown.copied_code_to_clipboard"));
                cx.notify();
            });
        },
    )
}

pub(crate) fn selectable_markdown_view(
    id: impl Into<creso_kit::ElementId>,
    markdown: impl Into<creso_kit::SharedString>,
    workspace: &WeakEntity<CresoWorkspace>,
) -> TextView {
    let (open_link, copied) = callbacks(workspace);
    selectable_markdown::selectable_markdown_view(id, markdown, open_link, copied)
}

pub(crate) fn selectable_markdown_state_view(
    state: &Entity<TextViewState>,
    workspace: &WeakEntity<CresoWorkspace>,
) -> TextView {
    let (open_link, copied) = callbacks(workspace);
    selectable_markdown::selectable_markdown_state_view(state, open_link, copied)
}
