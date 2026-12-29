//! Finds the notes of one version in `CHANGELOG.md`. Only the build script needs it, which embeds
//! them.

pub(crate) fn release_notes<'a>(changelog: &'a str, version: &str) -> Option<&'a str> {
    changelog.split("\n## ").skip(1).find_map(|section| {
        let (heading, body) = section.split_once('\n')?;
        let body = body.trim();
        (heading.trim_end() == version && !body.is_empty()).then_some(body)
    })
}
