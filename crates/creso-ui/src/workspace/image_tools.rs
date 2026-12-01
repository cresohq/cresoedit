use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_core::{DocumentId, FileKind, PaneId};
use creso_extensions::addons::AddonCommand;
use creso_extensions::image_api::{
    ImageMode, ImageOperation, ImageSelection, ImageSize, ImageTool, PreparedImage, RasterFormat,
};
use gpui_kit::{App, BackgroundExecutor, Context, Window};

use super::CresoWorkspace;

mod resize;
use resize::ResizeControls;

pub(crate) struct ImageEdit {
    token: Arc<()>,
    command: AddonCommand,
    pub(crate) preview: Option<EditPreview>,
    pub(crate) resize: Option<ResizeControls>,
    pub(crate) exporting: bool,
    executor: BackgroundExecutor,
}

pub(crate) struct EditPreview {
    pub(crate) image: Arc<PreparedImage>,
    pub(crate) selection: Option<ImageSelection>,
    pub(crate) anchor: Option<(PaneId, [f64; 2])>,
}

impl ImageEdit {
    pub(crate) fn operation(&self, cx: &App) -> Option<ImageOperation> {
        let preview = self.preview.as_ref()?;
        match &self.resize {
            Some(controls) => Some(ImageOperation::Resize(controls.settings(cx)?)),
            None => preview.selection.map(ImageOperation::Selection),
        }
    }
}

impl Drop for ImageEdit {
    fn drop(&mut self) {
        if let Some(preview) = self.preview.take() {
            self.executor.spawn(async move { drop(preview) }).detach();
        }
    }
}

impl CresoWorkspace {
    pub(crate) fn begin_image_edit(
        &mut self,
        doc_id: DocumentId,
        tool: ImageTool,
        command: AddonCommand,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(path) = self
            .tabs
            .document(doc_id)
            .and_then(|doc| doc.path())
            .map(PathBuf::from)
        else {
            return;
        };
        let Some(format) = RasterFormat::from_path(&path) else {
            return;
        };
        let viewer = self.image_viewers.entry(doc_id).or_default();
        if viewer.edit.is_some() {
            return;
        }
        let token = Arc::new(());
        let resize = (command.image_mode == Some(ImageMode::Resize))
            .then(|| ResizeControls::new(format, cx));
        viewer.edit = Some(ImageEdit {
            token: token.clone(),
            command,
            preview: None,
            resize,
            exporting: false,
            executor: cx.background_executor().clone(),
        });
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { tool.prepare(&path, format) })
                .await;
            let mut result = Some(result);
            let _ = this.update(cx, |ws, cx| {
                let Some(edit) = ws.active_image_edit(doc_id, &token) else {
                    return;
                };
                match result.take() {
                    Some(Ok(image)) => {
                        edit.preview = Some(EditPreview {
                            image: Arc::new(image),
                            selection: None,
                            anchor: None,
                        });
                    }
                    Some(Err(error)) => {
                        ws.cancel_image_edit(doc_id, cx);
                        ws.set_error(format!("Could not prepare image: {error}"));
                    }
                    None => {}
                }
                cx.notify();
            });
            if let Some(result) = result {
                cx.background_executor()
                    .spawn(async move { drop(result) })
                    .detach();
            }
        })
        .detach();
    }

    pub(crate) fn cancel_image_edit(&mut self, doc_id: DocumentId, cx: &mut Context<'_, Self>) {
        if let Some(viewer) = self.image_viewers.get_mut(&doc_id) {
            viewer.edit = None;
            cx.notify();
        }
    }

    pub(crate) fn export_image_edit(
        &mut self,
        doc_id: DocumentId,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(source) = self.tabs.document(doc_id).and_then(|doc| doc.path()) else {
            return;
        };
        let Some(edit) = self
            .image_viewers
            .get_mut(&doc_id)
            .and_then(|viewer| viewer.edit.as_mut())
        else {
            return;
        };
        let Some(operation) = edit.operation(cx).filter(|_| !edit.exporting) else {
            return;
        };
        let suffix = if matches!(operation, ImageOperation::Resize(_)) {
            "small"
        } else {
            "edited"
        };
        let Some((folder, suggested_name)) = export_prompt(source, suffix) else {
            return;
        };
        edit.exporting = true;
        let token = edit.token.clone();
        let receiver = cx.prompt_for_new_path(folder, Some(&suggested_name));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let target = match receiver.await {
                Ok(Ok(Some(target))) => target,
                result => {
                    let _ = this.update(cx, |ws, cx| {
                        if let Some(edit) = ws.active_image_edit(doc_id, &token) {
                            edit.exporting = false;
                            if let Ok(Err(error)) = result {
                                ws.set_error(format!("Save dialog failed: {error}"));
                            }
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let Ok(Some((image, command))) = this.update(cx, |ws, _| {
                let edit = ws.active_image_edit(doc_id, &token)?;
                let preview = edit.preview.as_ref()?;
                Some((preview.image.clone(), edit.command.id.clone()))
            }) else {
                return;
            };
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let bytes = image.export(command, operation, &target)?;
                    Ok::<_, creso_extensions::ExtensionError>((target, image.source_bytes(), bytes))
                })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| {
                let Some(edit) = ws.active_image_edit(doc_id, &token) else {
                    return;
                };
                edit.exporting = false;
                match outcome {
                    Ok((target, original_bytes, bytes)) => {
                        ws.cancel_image_edit(doc_id, cx);
                        let message = if matches!(operation, ImageOperation::Resize(_)) {
                            format!(
                                "Saved image copy · {} → {}",
                                FileKind::format_byte_size(original_bytes),
                                FileKind::format_byte_size(bytes)
                            )
                        } else {
                            format!("Saved image copy: {}", target.display())
                        };
                        ws.set_info(message);
                        ws.open_paths_async(vec![target], window, cx);
                    }
                    Err(error) => ws.set_error(format!("Could not save image copy: {error}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn active_image_edit(&mut self, doc_id: DocumentId, token: &Arc<()>) -> Option<&mut ImageEdit> {
        self.image_viewers
            .get_mut(&doc_id)?
            .edit
            .as_mut()
            .filter(|edit| Arc::ptr_eq(&edit.token, token))
    }
}

fn export_prompt<'a>(source: &'a Path, suffix: &str) -> Option<(&'a Path, String)> {
    let format = RasterFormat::from_path(source)?;
    let stem = source.file_stem()?.to_string_lossy();
    Some((
        source.parent()?,
        format!("{stem}-{suffix}.{}", format.extension()),
    ))
}

/// Turns a drag in normalized image coordinates into a rectangle with integer pixel edges.
pub(crate) fn image_selection_between(
    start: [f64; 2],
    end: [f64; 2],
    size: ImageSize,
) -> Option<ImageSelection> {
    let edge = |ratio: f64, length| {
        num_traits::cast::<_, u32>((ratio.clamp(0.0, 1.0) * f64::from(length)).round())
    };
    let [start_x, start_y] = start;
    let [end_x, end_y] = end;
    let (a, b) = (edge(start_x, size.width)?, edge(end_x, size.width)?);
    let (c, d) = (edge(start_y, size.height)?, edge(end_y, size.height)?);
    let selection = ImageSelection {
        x: a.min(b),
        y: c.min(d),
        width: a.abs_diff(b),
        height: c.abs_diff(d),
    };
    selection.fits(size).then_some(selection)
}

#[cfg(test)]
mod tests {
    use super::{ImageSelection, ImageSize, image_selection_between};

    #[test]
    fn drag_is_clamped_and_direction_independent() {
        let size = ImageSize {
            width: 200,
            height: 100,
        };
        let expected = ImageSelection {
            x: 50,
            y: 0,
            width: 150,
            height: 50,
        };
        assert_eq!(
            image_selection_between([1.2, 0.5], [0.25, -0.5], size),
            Some(expected)
        );
        assert_eq!(
            image_selection_between([0.25, -0.5], [1.2, 0.5], size),
            Some(expected)
        );
        assert_eq!(
            image_selection_between([0.0, 0.0], [1.0, 1.0], size).map(|rect| rect.width),
            Some(200)
        );
    }

    #[test]
    fn empty_or_invalid_drag_has_no_selection() {
        let size = ImageSize {
            width: 200,
            height: 100,
        };
        assert_eq!(image_selection_between([0.0, 0.0], [0.0, 1.0], size), None);
        assert_eq!(
            image_selection_between([f64::NAN, 0.0], [1.0, 1.0], size),
            None
        );
    }
}
