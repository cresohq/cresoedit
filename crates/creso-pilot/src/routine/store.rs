//! `routines.json` in the project's Pilot folder (outside the repository).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::Routine;
use crate::store::{PilotStore, StoreError, read_json, write_json};

const ROUTINES_FILE: &str = "routines.json";
const FILE_VERSION: u32 = 1;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct RoutinesFile {
    version: u32,
    routines: Vec<Routine>,
}

impl PilotStore {
    /// The project's routines file.
    pub fn routines_path(&self) -> PathBuf {
        self.dir().join(ROUTINES_FILE)
    }

    /// Worktree of a routine that runs in its own worktree (`routine-worktrees/<id>`).
    pub fn routine_worktree(&self, id: &str) -> PathBuf {
        self.dir().join("routine-worktrees").join(id)
    }

    /// Loads the project's routines (empty when it has none).
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when the file exists but cannot be read.
    pub fn load_routines(&self) -> Result<Vec<Routine>, StoreError> {
        Ok(read_json::<RoutinesFile>(&self.routines_path())?
            .map_or_else(Vec::new, |file| file.routines))
    }

    /// Saves the project's routines.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError`] when writing fails.
    pub fn save_routines(&self, routines: &[Routine]) -> Result<(), StoreError> {
        write_json(
            &self.routines_path(),
            &RoutinesFile {
                version: FILE_VERSION,
                routines: routines.to_vec(),
            },
        )
    }
}
