use std::error::Error;

use creso_extension_api::editors::{MAX_TILE_BYTES, MAX_TILE_SIDE, TileFormat};

use super::{TileFiles, TileRequest, decode, read_limited};

fn png(width: u32, height: u32) -> Result<Vec<u8>, Box<dyn Error>> {
    let image = image::RgbaImage::from_fn(width, height, |x, _| {
        image::Rgba([10, 20, 30, 40 + u8::try_from(x).unwrap_or(0)])
    });
    let mut bytes = Vec::new();
    image.write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Png,
    )?;
    Ok(bytes)
}

#[test]
fn raw_pixels_become_bgra_and_must_have_the_requested_length() {
    let rgba = [1, 2, 3, 4, 5, 6, 7, 8];
    assert_eq!(
        decode(TileFormat::Rgba, &rgba, 2, 1),
        Ok(vec![3, 2, 1, 4, 7, 6, 5, 8])
    );
    assert!(decode(TileFormat::Rgba, &rgba, 1, 1).is_err());
    assert!(decode(TileFormat::Rgba, &rgba, 3, 1).is_err());
}

#[test]
fn png_tiles_must_have_the_requested_size() -> Result<(), Box<dyn Error>> {
    let bytes = png(3, 2)?;
    let pixels = decode(TileFormat::Png, &bytes, 3, 2)?;
    assert_eq!(pixels.len(), 3 * 2 * 4);
    assert_eq!(pixels.get(..4), Some(&[30, 20, 10, 40][..]));
    assert!(decode(TileFormat::Png, &bytes, 2, 3).is_err());
    assert!(decode(TileFormat::Png, b"not a png", 3, 2).is_err());
    Ok(())
}

#[test]
fn requests_keep_their_limits() {
    let request = TileRequest {
        page: 0,
        scale: 1.0,
        x: 0,
        y: 0,
        width: MAX_TILE_SIDE,
        height: 1,
    };
    assert!(request.valid());
    assert!(
        !TileRequest {
            width: MAX_TILE_SIDE + 1,
            ..request
        }
        .valid()
    );
    assert!(
        !TileRequest {
            height: 0,
            ..request
        }
        .valid()
    );
    assert!(
        !TileRequest {
            scale: f32::NAN,
            ..request
        }
        .valid()
    );
    assert!(
        !TileRequest {
            scale: 0.0,
            ..request
        }
        .valid()
    );
}

#[test]
fn tile_files_are_private_unique_and_size_limited() -> Result<(), Box<dyn Error>> {
    let files = TileFiles::default();
    let first = files.next_path()?;
    let second = files.next_path()?;
    assert_ne!(first, second);
    assert_eq!(first.parent(), second.parent());
    assert!(read_limited(&first).is_err(), "nothing written");
    std::fs::write(&first, vec![0; usize::try_from(MAX_TILE_BYTES)?])?;
    assert_eq!(read_limited(&first)?.len() as u64, MAX_TILE_BYTES);
    std::fs::write(&second, vec![0; usize::try_from(MAX_TILE_BYTES)? + 1])?;
    assert!(read_limited(&second).is_err());
    let folder = first.parent().map(std::path::Path::to_path_buf);
    drop(files);
    assert!(
        folder.is_some_and(|folder| !folder.exists()),
        "removed with the document"
    );
    Ok(())
}
