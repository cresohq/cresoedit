//! Embeds the release notes of this version instead of the whole changelog.

use std::io::Write as _;
use std::{env, error::Error, fs, io, path::Path};

#[path = "src/updater/release_notes/section.rs"]
mod section;

const CHANGELOG: &str = "../../CHANGELOG.md";

#[expect(clippy::disallowed_methods, reason = "a build script has no UI thread")]
fn main() -> Result<(), Box<dyn Error>> {
    let mut cargo = io::stdout();
    for path in [
        CHANGELOG,
        "build.rs",
        "src/updater/release_notes/section.rs",
    ] {
        writeln!(cargo, "cargo::rerun-if-changed={path}")?;
    }
    // A Windows checkout may have CRLF line ends.
    let changelog = fs::read_to_string(CHANGELOG)?.replace("\r\n", "\n");
    let notes = section::release_notes(&changelog, &env::var("CARGO_PKG_VERSION")?);
    let target = Path::new(&env::var("OUT_DIR")?).join("release-notes.md");
    fs::write(target, notes.unwrap_or_default())?;
    Ok(())
}
