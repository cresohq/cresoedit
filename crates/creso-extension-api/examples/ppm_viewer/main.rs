//! PPM Viewer: a canvas editor (`surface = "canvas"`) that shows `.ppm` images.
//!
//! - CresoEdit scrolls and zooms; the extension only draws the tiles it is asked for, scaled
//!   with nearest-neighbor sampling, as raw RGBA.
//! - Drag to select a rectangle. CresoEdit draws it as an overlay while the pointer moves, so no
//!   tile is drawn again; the status line shows its size. Copy puts `x y width height` on the
//!   clipboard, Escape clears it.
//! - Reads binary (`P6`) and text (`P3`) files with up to 16 bits per channel. It is a viewer:
//!   the file is never written.

use std::collections::HashMap;

use creso_extension_api::editors::{
    self, Canvas, CanvasPoint, CanvasUpdate, Effect, Input, InputParams, Layout, OpenParams,
    Overlay, PointerAction, Region, Tile, TileFormat, TileParams, Tone, method,
};
use creso_extension_api::session::{self, Context, Handle, Incoming, Reply, Service};
use serde::Serialize;

/// A decoded image: `width × height` RGB pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Image {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

/// Splits the header into tokens, skipping `#` comments; returns the tokens and where the pixel
/// data of a binary file starts.
fn header(bytes: &[u8], count: usize) -> Result<(Vec<String>, usize), String> {
    let mut tokens = Vec::new();
    let mut at = 0;
    while tokens.len() < count {
        match bytes.get(at) {
            None => return Err("The file ends inside its header".into()),
            Some(b'#') => {
                while bytes.get(at).is_some_and(|byte| *byte != b'\n') {
                    at += 1;
                }
            }
            Some(byte) if byte.is_ascii_whitespace() => at += 1,
            Some(_) => {
                let start = at;
                while bytes
                    .get(at)
                    .is_some_and(|byte| !byte.is_ascii_whitespace() && *byte != b'#')
                {
                    at += 1;
                }
                tokens
                    .push(String::from_utf8_lossy(bytes.get(start..at).unwrap_or_default()).into());
            }
        }
    }
    // One whitespace byte separates the header from binary pixels.
    Ok((tokens, at + 1))
}

fn number(token: Option<&String>) -> Result<u32, String> {
    token
        .and_then(|token| token.parse().ok())
        .ok_or_else(|| "Invalid number in the header".to_owned())
}

/// Decodes a `P6` or `P3` file.
fn parse(bytes: &[u8]) -> Result<Image, String> {
    let (tokens, data) = header(bytes, 4)?;
    let binary = match tokens.first().map(String::as_str) {
        Some("P6") => true,
        Some("P3") => false,
        _ => return Err("Not a PPM file (P3 or P6)".into()),
    };
    let (width, height, max) = (
        number(tokens.get(1))?,
        number(tokens.get(2))?,
        number(tokens.get(3))?,
    );
    if width == 0 || height == 0 || width > editors::MAX_SIDE || height > editors::MAX_SIDE {
        return Err("Unsupported image size".into());
    }
    if !(1..=65_535).contains(&max) {
        return Err("Unsupported maximum value".into());
    }
    let samples = usize::try_from(u64::from(width) * u64::from(height) * 3)
        .map_err(|_| "The image is too large".to_owned())?;
    let scale = |value: u32| u8::try_from(value.min(max) * 255 / max).unwrap_or(u8::MAX);
    let rgb: Vec<u8> = if binary {
        let wide = max > 255;
        let size = if wide { 2 } else { 1 };
        let pixels = bytes
            .get(data..)
            .filter(|rest| rest.len() >= samples * size)
            .ok_or_else(|| "The file ends inside its pixels".to_owned())?;
        pixels
            .chunks_exact(size)
            .take(samples)
            .map(|sample| match sample {
                [high, low] => scale(u32::from(u16::from_be_bytes([*high, *low]))),
                [value] => scale(u32::from(*value)),
                _ => 0,
            })
            .collect()
    } else {
        let text = String::from_utf8_lossy(bytes.get(data.saturating_sub(1)..).unwrap_or_default());
        let mut values = Vec::with_capacity(samples);
        let mut words = text
            .lines()
            .map(|line| line.split('#').next().unwrap_or_default())
            .flat_map(str::split_whitespace);
        while values.len() < samples {
            let value = number(words.next().map(str::to_owned).as_ref())?;
            values.push(scale(value));
        }
        values
    };
    Ok(Image { width, height, rgb })
}

impl Image {
    /// RGBA pixels of the tile `params` asks for, scaled with nearest-neighbor sampling.
    fn tile(&self, params: &TileParams) -> Vec<u8> {
        let scale = f64::from(params.scale.max(0.001));
        let pixels = u64::from(params.width) * u64::from(params.height);
        let mut out = Vec::with_capacity(usize::try_from(pixels * 4).unwrap_or(0));
        for y in 0..params.height {
            let row = u64::from(source(params.y + y, scale, self.height)) * u64::from(self.width);
            for x in 0..params.width {
                let index = (row + u64::from(source(params.x + x, scale, self.width))) * 3;
                let at = usize::try_from(index).unwrap_or(usize::MAX);
                let pixel = self.rgb.get(at..at.saturating_add(3)).unwrap_or(&[0, 0, 0]);
                out.extend_from_slice(pixel);
                out.push(255);
            }
        }
        out
    }
}

/// The source pixel under the middle of output pixel `pixel` at `scale`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a positive whole number below the image side"
)]
fn source(pixel: u32, scale: f64, size: u32) -> u32 {
    let value = ((f64::from(pixel) + 0.5) / scale).floor();
    if value <= 0.0 {
        0
    } else {
        value.min(f64::from(size - 1)) as u32
    }
}

/// An open image and its selection in image pixels: `[x, y, width, height]`.
#[derive(Debug)]
struct Viewer {
    path: String,
    image: Image,
    anchor: Option<(f32, f32)>,
    selection: Option<[f32; 4]>,
}

impl Viewer {
    fn layout(&self) -> Layout {
        Layout {
            canvas: Some(Canvas::single(self.image.width, self.image.height)),
            status: Some(self.status()),
            read_only: true,
            ..Layout::default()
        }
    }

    fn status(&self) -> String {
        let size = format!("{} × {} px", self.image.width, self.image.height);
        match self.selection {
            Some([x, y, w, h]) => format!("{size} · selection {w} × {h} at {x}, {y}"),
            None => size,
        }
    }

    /// `point` rounded to whole pixels inside the image.
    #[expect(
        clippy::cast_precision_loss,
        reason = "image sides are at most 2^20, exact in f32"
    )]
    fn clamp(&self, point: CanvasPoint) -> (f32, f32) {
        let clamp = |value: f32, size: u32| value.round().clamp(0.0, size as f32);
        (
            clamp(point.x, self.image.width),
            clamp(point.y, self.image.height),
        )
    }

    /// The selection as overlay shapes: a translucent rectangle and its size.
    fn overlays(&self) -> Vec<Overlay> {
        let Some([x, y, width, height]) = self.selection else {
            return Vec::new();
        };
        vec![
            Overlay::Rect {
                region: Region {
                    page: 0,
                    x,
                    y,
                    width,
                    height,
                },
                tone: Tone::Accent,
                filled: true,
            },
            Overlay::Label {
                page: 0,
                x,
                y: y + height + 4.0,
                text: format!("{width} × {height}"),
                tone: Tone::Accent,
            },
        ]
    }

    /// An effect that shows the current selection.
    fn selection_effect(&self) -> Effect {
        Effect {
            canvas: Some(CanvasUpdate {
                redraw: Vec::new(),
                overlays: Some(self.overlays()),
                reveal: None,
                ..CanvasUpdate::default()
            }),
            status: Some(self.status()),
            ..Effect::default()
        }
    }

    fn input(&mut self, params: InputParams) -> Effect {
        match params.input {
            Input::Pointer { action, point, .. } => {
                let (x, y) = self.clamp(point);
                if action == PointerAction::Down {
                    self.anchor = Some((x, y));
                    self.selection = None;
                } else if let Some((ax, ay)) = self.anchor {
                    let rect = [ax.min(x), ay.min(y), (x - ax).abs(), (y - ay).abs()];
                    self.selection = (rect[2] > 0.0 && rect[3] > 0.0).then_some(rect);
                    if action == PointerAction::Up {
                        self.anchor = None;
                    }
                }
                self.selection_effect()
            }
            Input::Key { key, .. } if key == "escape" => {
                self.selection = None;
                self.selection_effect()
            }
            Input::Copy => Effect {
                clipboard: self
                    .selection
                    .map(|[x, y, w, h]| format!("{x} {y} {w} {h}")),
                ..Effect::default()
            },
            _ => Effect::default(),
        }
    }
}

#[derive(Default)]
struct PpmViewer {
    files: HashMap<Handle, Viewer>,
}

fn reply(value: &impl Serialize) -> Reply {
    serde_json::to_value(value).map_or_else(|error| Reply::Error(error.to_string()), Reply::Value)
}

fn params<T: serde::de::DeserializeOwned>(request: &Incoming) -> Result<T, Reply> {
    serde_json::from_value(request.params.clone()).map_err(|error| Reply::Error(error.to_string()))
}

fn read(path: &str) -> Result<Image, Reply> {
    let bytes = std::fs::read(path).map_err(|error| Reply::Error(error.to_string()))?;
    parse(&bytes).map_err(Reply::Error)
}

impl PpmViewer {
    fn handle(&mut self, handle: Handle, request: &Incoming) -> Result<Reply, Reply> {
        if request.method == method::OPEN {
            let open: OpenParams = params(request)?;
            let viewer = Viewer {
                image: read(&open.path)?,
                path: open.path,
                anchor: None,
                selection: None,
            };
            let layout = viewer.layout();
            self.files.insert(handle, viewer);
            return Ok(reply(&layout));
        }
        let viewer = self
            .files
            .get_mut(&handle)
            .ok_or_else(|| Reply::Error("This file is not open".into()))?;
        match request.method.as_str() {
            method::TILE => {
                let tile: TileParams = params(request)?;
                std::fs::write(&tile.path, viewer.image.tile(&tile))
                    .map_err(|error| Reply::Error(error.to_string()))?;
                Ok(reply(&Tile {
                    format: TileFormat::Rgba,
                }))
            }
            method::INPUT => Ok(reply(&viewer.input(params(request)?))),
            // Nothing to write: the viewer never changes the file.
            method::SAVE => Ok(reply(&Effect {
                dirty: Some(false),
                ..Effect::default()
            })),
            method::RELOAD => {
                viewer.image = read(&viewer.path)?;
                viewer.selection = None;
                Ok(reply(&viewer.layout()))
            }
            other => Err(Reply::Error(format!("Unknown method {other}"))),
        }
    }
}

impl Service for PpmViewer {
    fn call(&mut self, _context: &mut Context<'_>, request: Incoming) -> Reply {
        let Some(handle) = request.handle else {
            return Reply::Error("Expected a document handle".into());
        };
        self.handle(handle, &request).unwrap_or_else(|error| error)
    }

    fn release(&mut self, handle: Handle) {
        self.files.remove(&handle);
    }
}

fn main() -> std::io::Result<()> {
    session::serve(&[editors::CAPABILITY], PpmViewer::default())
}

#[cfg(test)]
mod tests;
