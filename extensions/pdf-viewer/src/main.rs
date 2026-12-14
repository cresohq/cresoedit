//! PDF Viewer extension: serves the canvas editor for `.pdf` files over the session protocol.

use creso_extension_api::editors;
use creso_extension_api::session;

fn main() -> std::io::Result<()> {
    let viewer = creso_pdf_viewer::service::PdfViewer::new(creso_pdf_viewer::engine());
    session::serve(&[editors::CAPABILITY], viewer)
}
