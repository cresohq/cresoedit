//! PDF Viewer extension: serves the paged-document protocol over stdin/stdout with PDFium.

fn main() -> std::io::Result<()> {
    creso_pdf_viewer::serve(std::io::stdin().lock(), std::io::stdout().lock())
}
