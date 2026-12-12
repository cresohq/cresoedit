//! Regression test for #225: an `espeak-ng-data` folder in the working directory
//! (for example a cloned repository CresoEdit was started in) must never be
//! loaded by espeak-ng.
//!
//! Lives in its own test binary because it changes the process's working
//! directory and espeak-ng initializes only once per process.

use std::error::Error;
use std::{env, fs};

#[test]
fn a_data_folder_in_the_working_directory_is_ignored() -> Result<(), Box<dyn Error>> {
    let project = tempfile::tempdir()?;
    // Empty, so espeak-ng fails to start if it reads this folder instead of its real data.
    fs::create_dir(project.path().join("espeak-ng-data"))?;
    let previous = env::current_dir()?;
    env::set_current_dir(project.path())?;
    let phonemes = espeak_rs::text_to_phonemes("test", "en-us", None);
    env::set_current_dir(previous)?;
    assert_eq!(phonemes?.join(""), "tˈɛst");
    Ok(())
}
