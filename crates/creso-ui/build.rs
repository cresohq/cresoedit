//! Embeds the changelog, of which the app shows what is new since the version used before.

use std::io::Write as _;
use std::{env, error::Error, fs, io, path::Path};

const CHANGELOG: &str = "../../CHANGELOG.md";

#[expect(clippy::disallowed_methods, reason = "a build script has no UI thread")]
fn main() -> Result<(), Box<dyn Error>> {
    let mut cargo = io::stdout();
    for path in [CHANGELOG, "build.rs"] {
        writeln!(cargo, "cargo::rerun-if-changed={path}")?;
    }
    // A Windows checkout may have CRLF line ends.
    let changelog = fs::read_to_string(CHANGELOG)?.replace("\r\n", "\n");
    let target = Path::new(&env::var("OUT_DIR")?).join("changelog.md");
    fs::write(target, changelog)?;
    Ok(())
}
