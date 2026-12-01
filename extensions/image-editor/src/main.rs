//! Standalone Image Editor package for CresoEdit.

mod raster;

use std::io;

use creso_extension_api::image::ImageResponse;

fn main() -> Result<(), serde_json::Error> {
    let request = serde_json::from_reader(io::stdin().lock())?;
    let response = raster::respond(request).unwrap_or_else(|error| ImageResponse::Error {
        message: error.to_string(),
    });
    serde_json::to_writer(io::stdout().lock(), &response)
}
