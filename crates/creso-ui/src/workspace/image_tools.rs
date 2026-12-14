use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_core::{DocumentId, FileKind};
use creso_extensions::addons::{AddonCommand, AddonManifest};
use creso_extensions::image_api::{ImageMode, ImageOperation, PreparedImage, RasterFormat};
use gpui_kit::{App, BackgroundExecutor, Context, Window};

use super::CresoWorkspace;

mod canvas;
mod inventory;
pub(super) use inventory::reconcile_image_edits;
mod resize;
use canvas::EditCanvas;
use resize::ResizeControls;

pub(crate) struct ImageEdit {
    token: Arc<()>,
    command: AddonCommand,
    /// Package of the tool the edit started with, compared after every inventory change.
    tool: AddonManifest,
    /// The user chose to keep this edit after its tool changed or was removed.
    kept_after_tool_change: bool,
    pub(crate) preview: Option<EditPreview>,
    pub(crate) resize: Option<ResizeControls>,
    pub(crate) exporting: bool,
    executor: BackgroundExecutor,
}

pub(crate) struct EditPreview {
    pub(crate) image: Arc<PreparedImage>,
    canvas: EditCanvas,
}

impl ImageEdit {
    pub(crate) fn operation(&self, cx: &App) -> Option<ImageOperation> {
        let preview = self.preview.as_ref()?;
        if let Some(controls) = &self.resize {
            return Some(ImageOperation::Resize(controls.settings(cx)?));
        }
        if let Some(marks) = preview.annotations() {
            return (!marks.marks.is_empty())
                .then(|| ImageOperation::Annotate(marks.marks.clone()));
        }
        preview.crop_selection().map(ImageOperation::Selection)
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
    /// Image actions for `format`: each enabled image tool's commands, with the tool's ID.
    pub(crate) fn image_actions(
        &self,
        format: RasterFormat,
    ) -> impl Iterator<Item = (&str, &AddonCommand)> {
        self.extensions
            .image_tools()
            .filter(move |(_, manifest)| manifest.image_formats.contains(&format))
            .flat_map(|(_, manifest)| {
                manifest
                    .commands
                    .iter()
                    .map(|command| (manifest.id.as_str(), command))
            })
    }

    /// Starts `command` of the image tool `addon` on the image `doc_id`.
    pub(crate) fn begin_image_edit(
        &mut self,
        doc_id: DocumentId,
        addon: &str,
        command: AddonCommand,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some((tool, manifest)) = self
            .extensions
            .image_tools()
            .find(|(_, manifest)| manifest.id == addon)
            .map(|(tool, manifest)| (tool.clone(), manifest.clone()))
        else {
            return;
        };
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
        let resize = (command.image_interaction() == ImageMode::Resize)
            .then(|| ResizeControls::new(format, cx));
        viewer.edit = Some(ImageEdit {
            token: token.clone(),
            command,
            tool: manifest,
            kept_after_tool_change: false,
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
                            canvas: EditCanvas::new(edit.command.image_interaction(), image.size()),
                            image: Arc::new(image),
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
        let resized = matches!(operation, ImageOperation::Resize(_));
        let suffix = match &operation {
            ImageOperation::Resize(_) => "small",
            ImageOperation::Annotate(_) => "annotated",
            ImageOperation::Selection(_) => "edited",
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
                        let message = if resized {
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
