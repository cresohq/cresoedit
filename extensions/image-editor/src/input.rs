//! What toolbar buttons, keys, the pointer and dialog answers do to an open image.

use creso_extension_api::dialog::{Answer, Dialog, Response};
use creso_extension_api::editors::{
    CanvasPoint, Effect, Input, InputParams, PointerAction, RecoveryAction, Region,
};

use crate::annotation::{Annotation, AnnotationShape, annotation_width};
use crate::crop::{self, CropDrag};
use crate::dialogs;
use crate::doc::{ImageDoc, Mode};
use crate::edit::{Axis, Op, Turn};
use crate::raster::EditError;
use crate::types::Rect;

/// The answer to one input: what changed, and a dialog to show for the document.
#[derive(Debug, Default)]
pub(crate) struct Outcome {
    pub(crate) effect: Effect,
    pub(crate) dialog: Option<Dialog>,
}

impl From<Effect> for Outcome {
    fn from(effect: Effect) -> Self {
        Self {
            effect,
            dialog: None,
        }
    }
}

fn message(error: &EditError) -> Effect {
    Effect {
        message: Some(error.to_string()),
        ..Effect::default()
    }
}

impl ImageDoc {
    /// Handles one input.
    pub(crate) fn input(&mut self, params: InputParams) -> Outcome {
        match params.input {
            Input::Command { id } => self.command(&id),
            Input::Key { key, .. } => self.key(&key).into(),
            Input::Pointer { action, point, .. } => self.pointer(action, point).into(),
            Input::Undo => self.history_step(false).into(),
            Input::Redo => self.history_step(true).into(),
            Input::Answer { answer } => self.answer(&answer).into(),
            _ => Outcome::default(),
        }
    }

    fn command(&mut self, id: &str) -> Outcome {
        let effect = match id {
            "crop" => {
                self.mode = match self.mode {
                    Mode::Crop { .. } => Mode::View,
                    _ => Mode::Crop {
                        rect: Rect::full(self.size()),
                        drag: None,
                    },
                };
                self.mode_effect()
            }
            "annotate" => {
                self.mode = match self.mode {
                    Mode::Annotate { .. } => Mode::View,
                    _ => Mode::Annotate { draft: None },
                };
                self.mode_effect()
            }
            "cancel" => {
                self.mode = Mode::View;
                self.mode_effect()
            }
            "apply-crop" => self.apply_crop(),
            "rotate-left" => self.edit(Op::Rotate { turn: Turn::Left }),
            "rotate-right" => self.edit(Op::Rotate { turn: Turn::Right }),
            "flip-horizontal" => self.edit(Op::Flip {
                axis: Axis::Horizontal,
            }),
            "flip-vertical" => self.edit(Op::Flip {
                axis: Axis::Vertical,
            }),
            "resize" => {
                return Outcome {
                    effect: Effect::default(),
                    dialog: Some(dialogs::resize(self.format)),
                };
            }
            "color" => {
                return Outcome {
                    effect: Effect::default(),
                    dialog: Some(dialogs::color(self.color)),
                };
            }
            shape => match AnnotationShape::ALL.into_iter().find(|s| s.id() == shape) {
                Some(shape) => {
                    self.shape = shape;
                    if !matches!(self.mode, Mode::Annotate { .. }) {
                        self.mode = Mode::Annotate { draft: None };
                    }
                    self.mode_effect()
                }
                None => Effect::default(),
            },
        };
        effect.into()
    }

    fn key(&mut self, key: &str) -> Effect {
        match (key, &self.mode) {
            ("enter", Mode::Crop { .. }) => self.apply_crop(),
            ("escape", Mode::Annotate { draft: Some(_) }) => {
                self.mode = Mode::Annotate { draft: None };
                self.mode_effect()
            }
            ("escape", Mode::Crop { .. } | Mode::Annotate { .. }) => {
                self.mode = Mode::View;
                self.mode_effect()
            }
            _ => Effect::default(),
        }
    }

    fn apply_crop(&mut self) -> Effect {
        let Mode::Crop { rect, .. } = self.mode else {
            return Effect::default();
        };
        if rect == Rect::full(self.size()) {
            return Effect::default();
        }
        self.edit(Op::Crop { rect })
    }

    /// Applies `edit`, goes back to viewing (a crop rectangle no longer matches the new size)
    /// unless it was a shape, and records it for recovery.
    fn edit(&mut self, edit: Op) -> Effect {
        if let Err(error) = self.apply(edit) {
            return message(&error);
        }
        if !matches!(edit, Op::Annotate { .. }) {
            self.mode = Mode::View;
        }
        let mut effect = self.changed_effect();
        effect.recovery = self.record(&edit);
        effect
    }

    /// The recovery note for `edit`: the edit itself, so a restore needs no pointer events.
    fn record(&self, edit: &Op) -> Option<RecoveryAction> {
        self.recovery
            .then(|| serde_json::to_value(edit).ok())
            .flatten()
            .map(|context| RecoveryAction::Record { context })
    }

    fn history_step(&mut self, redo: bool) -> Effect {
        let stepped = if redo { self.redo() } else { self.undo() };
        match stepped {
            Ok(false) => Effect::default(),
            Ok(true) => {
                self.mode = Mode::View;
                let mut effect = self.changed_effect();
                effect.recovery = self.recovery.then_some(RecoveryAction::Record {
                    context: serde_json::Value::Null,
                });
                effect
            }
            Err(error) => message(&error),
        }
    }

    fn answer(&mut self, answer: &Answer) -> Effect {
        let Response::Submitted { values } = &answer.response else {
            if let Response::Picked { ids } = &answer.response
                && answer.token == dialogs::COLOR
                && let Some(color) = ids.first().and_then(|id| dialogs::picked_color(id))
            {
                self.color = color;
                return self.mode_effect();
            }
            return Effect::default();
        };
        if answer.token != dialogs::RESIZE {
            return Effect::default();
        }
        dialogs::resize_settings(values, self.format).map_or_else(
            || message(&EditError::Resize),
            |settings| self.edit(Op::Resize { settings }),
        )
    }

    fn pointer(&mut self, action: PointerAction, point: CanvasPoint) -> Effect {
        let size = self.size();
        let at = [f64::from(point.x), f64::from(point.y)];
        match (&mut self.mode, action) {
            (Mode::Crop { rect, drag }, PointerAction::Down) => {
                *drag = CropDrag::begin(*rect, at, crop::tolerance(size));
                Effect::default()
            }
            (Mode::Crop { rect, drag }, PointerAction::Drag | PointerAction::Up) => {
                let Some(active) = *drag else {
                    return Effect::default();
                };
                let moved = active.update(at, size);
                let changed = moved != *rect;
                *rect = moved;
                if action == PointerAction::Up {
                    *drag = None;
                }
                if changed {
                    self.mode_effect()
                } else {
                    Effect::default()
                }
            }
            (Mode::Annotate { draft }, PointerAction::Down) => {
                let inside = (0.0..=f64::from(size.width)).contains(&at[0])
                    && (0.0..=f64::from(size.height)).contains(&at[1]);
                *draft = inside.then(|| {
                    let start = image_point(at, size);
                    Annotation {
                        shape: self.shape,
                        color: self.color,
                        start,
                        end: start,
                    }
                });
                Effect::default()
            }
            (Mode::Annotate { draft }, PointerAction::Drag) => {
                let Some(mark) = draft.as_mut() else {
                    return Effect::default();
                };
                mark.end = image_point(at, size);
                self.overlay_effect()
            }
            (Mode::Annotate { draft }, PointerAction::Up) => {
                let Some(mut mark) = draft.take() else {
                    return Effect::default();
                };
                mark.end = image_point(at, size);
                if !mark.fits(size) {
                    return self.overlay_effect();
                }
                let mut effect = self.edit(Op::Annotate { mark });
                // Only the shape's box is drawn again, not the whole image.
                if effect.message.is_some() {
                    // Refused (for example too many edits): the shape must not stay on screen.
                    effect.canvas = Some(crate::overlays::update(self));
                } else {
                    effect.changed = creso_extension_api::editors::Changed::Nothing;
                    effect.layout = None;
                    effect.status = Some(self.status());
                    if let Some(canvas) = effect.canvas.as_mut() {
                        canvas.redraw = vec![redraw_region(mark, self.size())];
                    }
                }
                effect
            }
            (Mode::View, _) => Effect::default(),
        }
    }

    /// Only the overlays changed (the shape that follows the pointer).
    fn overlay_effect(&self) -> Effect {
        Effect {
            canvas: Some(crate::overlays::update(self)),
            ..Effect::default()
        }
    }
}

/// `at` rounded to a whole pixel inside an image of `size`.
fn image_point(at: [f64; 2], size: crate::types::ImageSize) -> [u32; 2] {
    let clamp = |value: f64, limit: u32| {
        num_traits::cast::<f64, u32>(value.round().clamp(0.0, f64::from(limit))).unwrap_or(0)
    };
    [clamp(at[0], size.width), clamp(at[1], size.height)]
}

/// The region a drawn shape covers, to draw again.
fn redraw_region(mark: Annotation, size: crate::types::ImageSize) -> Region {
    let [left, top, right, bottom] = mark.bounds(annotation_width(size));
    let to_f32 = |value: f64| num_traits::cast::<f64, f32>(value.max(0.0)).unwrap_or_default();
    Region {
        page: 0,
        x: to_f32(left),
        y: to_f32(top),
        width: to_f32(right - left),
        height: to_f32(bottom - top),
    }
}

#[cfg(test)]
mod tests;
