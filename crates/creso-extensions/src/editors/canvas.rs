//! Tiles of canvas editors (`surface = "canvas"`): the request, the host-owned file the extension
//! writes, and decoding it into BGRA pixels for the GPU.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use creso_extension_api::editors::{
    MAX_TILE_BYTES, MAX_TILE_SIDE, Tile, TileFormat, TileParams, method,
};

use super::{OpenDocument, QUICK_DEADLINE, invalid};
use crate::ExtensionError;

/// Smallest and largest scale the host asks for.
pub const MIN_SCALE: f32 = 0.01;
/// See [`MIN_SCALE`].
pub const MAX_SCALE: f32 = 64.0;

/// One tile to draw: a rectangle of page `page` drawn at `scale`, in pixels of that picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TileRequest {
    /// Page index from the top.
    pub page: u32,
    /// Pixels per logical pixel.
    pub scale: f32,
    /// Left edge in pixels.
    pub x: u32,
    /// Top edge in pixels.
    pub y: u32,
    /// Width in pixels, `1..=MAX_TILE_SIDE`.
    pub width: u32,
    /// Height in pixels, `1..=MAX_TILE_SIDE`.
    pub height: u32,
}

impl TileRequest {
    fn valid(&self) -> bool {
        (1..=MAX_TILE_SIDE).contains(&self.width)
            && (1..=MAX_TILE_SIDE).contains(&self.height)
            && self.scale.is_finite()
            && (MIN_SCALE..=MAX_SCALE).contains(&self.scale)
    }
}

/// A decoded tile: `width × height` pixels in BGRA order (as GPUI images expect).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TilePixels {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width × height × 4` bytes.
    pub bgra: Vec<u8>,
}

/// Where a document's tiles are written: a private folder, removed with the document.
#[derive(Debug, Default)]
pub(super) struct TileFiles {
    folder: OnceLock<tempfile::TempDir>,
    next: AtomicU64,
}

impl TileFiles {
    fn next_path(&self) -> Result<PathBuf, ExtensionError> {
        if self.folder.get().is_none() {
            let folder = tempfile::Builder::new()
                .prefix("creso-canvas-")
                .tempdir()
                .map_err(ExtensionError::Io)?;
            // Another thread may have won; its folder stays and this one is removed.
            let _ = self.folder.set(folder);
        }
        let folder = self.folder.get().ok_or_else(|| invalid("no tile folder"))?;
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        Ok(folder.path().join(format!("{number}.tile")))
    }
}

/// Removes a tile file when the request ends, also after a failure.
struct RemoveOnDrop(PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl OpenDocument {
    /// Draws one tile of a canvas document. Blocking; runs beside input, not after it.
    ///
    /// # Errors
    /// Fails for a grid document, an invalid request, a stopped session, a timeout, a missing
    /// or oversized file and pixels that do not match the request.
    pub fn tile(&self, request: TileRequest) -> Result<TilePixels, ExtensionError> {
        if !self.canvas || !request.valid() {
            return Err(invalid("invalid tile request"));
        }
        let path = self.tiles.next_path()?;
        let _cleanup = RemoveOnDrop(path.clone());
        let params = TileParams::new(
            request.page,
            request.scale,
            request.x,
            request.y,
            request.width,
            request.height,
            path.to_string_lossy(),
        );
        let tile: Tile = self.request(method::TILE, &params, QUICK_DEADLINE)?;
        let bytes = read_limited(&path)?;
        let bgra = decode(tile.format, &bytes, request.width, request.height).map_err(invalid)?;
        Ok(TilePixels {
            width: request.width,
            height: request.height,
            bgra,
        })
    }
}

/// The file's bytes, refusing more than [`MAX_TILE_BYTES`].
fn read_limited(path: &Path) -> Result<Vec<u8>, ExtensionError> {
    let file = std::fs::File::open(path).map_err(|_| invalid("the tile file is missing"))?;
    let mut bytes = Vec::new();
    file.take(MAX_TILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(ExtensionError::Io)?;
    if bytes.len() as u64 > MAX_TILE_BYTES {
        return Err(invalid("tile larger than 4 MiB"));
    }
    Ok(bytes)
}

/// Decodes a tile of `width × height` pixels into BGRA.
///
/// # Errors
/// Names what does not match: the format, the size or the length of raw pixels.
pub fn decode(
    format: TileFormat,
    bytes: &[u8],
    width: u32,
    height: u32,
) -> Result<Vec<u8>, &'static str> {
    let expected = u64::from(width) * u64::from(height) * 4;
    let mut pixels = match format {
        TileFormat::Rgba => {
            if bytes.len() as u64 != expected {
                return Err("raw tile has the wrong length");
            }
            bytes.to_vec()
        }
        TileFormat::Png => decode_png(bytes, width, height)?,
        _ => return Err("unsupported tile format"),
    };
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Ok(pixels)
}

fn decode_png(bytes: &[u8], width: u32, height: u32) -> Result<Vec<u8>, &'static str> {
    use image::ImageDecoder as _;
    let decoder = image::codecs::png::PngDecoder::new(std::io::Cursor::new(bytes))
        .map_err(|_| "invalid PNG tile")?;
    // Checked before decoding, so a small file cannot claim a huge picture.
    if decoder.dimensions() != (width, height) {
        return Err("PNG tile has the wrong size");
    }
    let image = image::DynamicImage::from_decoder(decoder).map_err(|_| "invalid PNG tile")?;
    Ok(image.into_rgba8().into_raw())
}

#[cfg(test)]
mod tests;
