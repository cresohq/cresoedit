//! Keeps unsaved backups with their project when its folder is renamed.

use std::io::Write as _;

use super::{MANIFEST_NAME, SlotId, UnsavedStore, read_manifest, write_private};
use crate::{CoreError, FolderMove};

impl UnsavedStore {
    /// Rewrites the project and file paths of `slot` for `moved`. Does nothing for a slot the
    /// move does not affect.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if the slot cannot be read or written.
    pub fn follow_folder_move(&self, slot: &SlotId, moved: &FolderMove) -> Result<(), CoreError> {
        let path = self.slot_dir(slot).join(MANIFEST_NAME);
        let Some(mut manifest) = read_manifest(&path)? else {
            return Ok(());
        };
        let mut changed = manifest
            .project
            .as_mut()
            .is_some_and(|project| moved.apply(project));
        for buffer in &mut manifest.buffers {
            changed |= buffer.path.as_mut().is_some_and(|path| moved.apply(path));
        }
        if changed {
            let serialized = toml::to_string_pretty(&manifest)?;
            write_private(&path, |file| file.write_all(serialized.as_bytes()))?;
        }
        Ok(())
    }
}
