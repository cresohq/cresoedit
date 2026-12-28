//! Requests that follow a click or a refresh request of an extension view.

use std::sync::Arc;
use std::time::Instant;

use creso_extensions::ui::HostAction;
use creso_extensions::views::RefreshDecision;
use creso_kit::Context;

use super::model::ViewKey;
use super::render_extension_views;
use crate::workspace::CresoWorkspace;

pub(super) fn extension_view_refresh_requested(
    ws: &mut CresoWorkspace,
    key: ViewKey,
    cx: &Context<'_, CresoWorkspace>,
) {
    let views = &mut ws.extensions.views;
    let Some(live) = views.live(&key.extension).cloned() else {
        return;
    };
    // Hidden views do not render, so an idle extension cannot keep the editor busy.
    if !live.is_visible(&key.view) {
        return;
    }
    match views.gate.request(&key.view_scope(), Instant::now()) {
        RefreshDecision::Now => render_extension_views(ws, live, vec![key.view], cx),
        RefreshDecision::Merged => {}
        RefreshDecision::After(delay) => {
            let generation = views.generation;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(delay).await;
                let _ = this.update(cx, |ws, cx| {
                    let views = &mut ws.extensions.views;
                    if views.generation != generation || !live.is_visible(&key.view) {
                        views.gate.reset();
                        return;
                    }
                    render_extension_views(ws, Arc::clone(&live), vec![key.view], cx);
                });
            })
            .detach();
        }
    }
}

/// Reports a click on a status item or tree row to its extension.
pub(crate) fn activate_extension_view(
    ws: &CresoWorkspace,
    key: ViewKey,
    item: Option<String>,
    cx: &Context<'_, CresoWorkspace>,
) {
    let Some(live) = ws.extensions.views.live(&key.extension).cloned() else {
        return;
    };
    let generation = ws.extensions.views.generation;
    cx.spawn(async move |this, cx| {
        let job = Arc::clone(&live);
        let view = key.view.clone();
        let result = cx
            .background_executor()
            .spawn(async move { job.activate(&view, item.as_deref()) })
            .await;
        let _ = this.update(cx, |ws, cx| {
            if ws.extensions.views.generation != generation {
                return;
            }
            match result {
                Ok(activation) => {
                    if let Some(message) = activation.message {
                        ws.set_info(message);
                    }
                    // The only action a click may answer with.
                    if let Some(HostAction::OpenUrl { url }) = activation.action {
                        cx.open_url(&url);
                    }
                    if activation.refresh {
                        render_extension_views(ws, live, vec![key.view], cx);
                    }
                }
                Err(error) => ws.set_error(format!("{}: {error}", key.extension)),
            }
            cx.notify();
        });
    })
    .detach();
}
