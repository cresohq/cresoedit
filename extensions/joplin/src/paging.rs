//! How the sidebar pages of a notebook split into sub-notebooks and notes.

/// Notebooks per sidebar page; CresoEdit accepts at most 256 items per page.
pub(crate) const FOLDERS_PER_PAGE: usize = 200;

/// What one sidebar page of a notebook shows: its sub-notebooks first, then its notes.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PagePlan {
    /// Sub-notebooks from `skip` on; `more` when further notebooks follow.
    Folders { skip: usize, more: bool },
    /// This page of the notes (Joplin numbers pages from 1).
    Notes(u32),
}

pub(crate) fn plan_page(folders: usize, page: u32) -> PagePlan {
    let folder_pages = folders.div_ceil(FOLDERS_PER_PAGE);
    let index = usize::try_from(page.max(1) - 1).unwrap_or(usize::MAX);
    if index < folder_pages {
        PagePlan::Folders {
            skip: index * FOLDERS_PER_PAGE,
            more: index + 1 < folder_pages,
        }
    } else {
        let note_page = index - folder_pages + 1;
        PagePlan::Notes(u32::try_from(note_page).unwrap_or(u32::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notebooks_come_first_in_bounded_pages_then_notes() {
        assert_eq!(plan_page(0, 1), PagePlan::Notes(1));
        assert_eq!(
            plan_page(3, 1),
            PagePlan::Folders {
                skip: 0,
                more: false
            }
        );
        assert_eq!(plan_page(3, 2), PagePlan::Notes(1));
        assert_eq!(
            plan_page(450, 1),
            PagePlan::Folders {
                skip: 0,
                more: true
            }
        );
        assert_eq!(
            plan_page(450, 3),
            PagePlan::Folders {
                skip: 400,
                more: false
            }
        );
        assert_eq!(plan_page(450, 5), PagePlan::Notes(2));
        assert_eq!(
            plan_page(200, 0),
            PagePlan::Folders {
                skip: 0,
                more: false
            }
        );
    }
}
