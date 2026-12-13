//! Where Save As writes a PDF tab.

use std::path::PathBuf;

use creso_extensions::paged_api::SaveTarget;

/// Save As target for a PDF. The dialog confirmed replacing the chosen file; a name without
/// `.pdf` gets the extension (so the tab stays a PDF) and never replaces an existing file.
pub(super) fn pdf_save_as_target(chosen: PathBuf) -> SaveTarget {
    let is_pdf = chosen
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"));
    if is_pdf {
        return SaveTarget::SaveAs {
            path: chosen,
            overwrite: true,
        };
    }
    let mut name = chosen.into_os_string();
    name.push(".pdf");
    SaveTarget::SaveAs {
        path: PathBuf::from(name),
        overwrite: false,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{SaveTarget, pdf_save_as_target};

    #[test]
    fn pdf_save_as_keeps_the_extension_and_only_replaces_confirmed_files() {
        assert_eq!(
            pdf_save_as_target(PathBuf::from("/tmp/a.PDF")),
            SaveTarget::SaveAs {
                path: PathBuf::from("/tmp/a.PDF"),
                overwrite: true
            }
        );
        assert_eq!(
            pdf_save_as_target(PathBuf::from("/tmp/notes.txt")),
            SaveTarget::SaveAs {
                path: PathBuf::from("/tmp/notes.txt.pdf"),
                overwrite: false
            }
        );
    }
}
