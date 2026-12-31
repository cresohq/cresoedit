use std::io::{Cursor, Write as _};

use super::{AddonError, AddonIcons, AddonSpec, LanguageAddon};
use crate::{ALL_LANGUAGES, LanguageId};
use zip::{ZipWriter, write::SimpleFileOptions};

fn build_go_archive(id: &str, extra: &[(&str, &[u8])]) -> Result<Vec<u8>, AddonError> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    archive.start_file("manifest.json", options)?;
    write!(
        archive,
        r#"{{"schema":1,"id":"{id}","version":"1.0.0","extensions":["go"]}}"#
    )?;
    archive.start_file("grammar.wasm", options)?;
    archive.write_all(b"\0asm\x01\0\0\0")?;
    archive.start_file("highlights.scm", options)?;
    archive.write_all(b"(identifier) @variable")?;
    for (name, bytes) in extra {
        archive.start_file(*name, options)?;
        archive.write_all(bytes)?;
    }
    Ok(archive.finish()?.into_inner())
}

#[test]
fn local_install_round_trips_and_rejects_the_wrong_language() -> Result<(), AddonError> {
    let directory = tempfile::tempdir()?;
    let spec =
        AddonSpec::for_language(LanguageId::Go).ok_or(AddonError::Invalid("missing Go entry"))?;
    assert!(LanguageAddon::load(spec, directory.path())?.is_none());
    let addon = LanguageAddon::from_release(spec, build_go_archive("go", &[])?, "1.0.0")?;
    assert!(addon.icons.is_empty());
    assert!(LanguageAddon::from_release(spec, build_go_archive("go", &[])?, "2.0.0").is_err());
    addon.save(spec, directory.path())?;
    assert_eq!(
        LanguageAddon::load(spec, directory.path())?
            .map(|addon| addon.version)
            .as_deref(),
        Some("1.0.0")
    );
    let metadata = LanguageAddon::load_metadata(spec, directory.path())?
        .ok_or(AddonError::Invalid("missing metadata"))?;
    assert_eq!(metadata.version, "1.0.0");
    assert_eq!(metadata.grammars.len(), 1);
    assert!(metadata.icons.is_empty());
    assert_eq!(
        metadata.grammars.first().map(|g| g.highlights.as_str()),
        Some("(identifier) @variable")
    );
    assert_eq!(
        LanguageAddon::load_grammar_wasm(spec, "go", directory.path())?,
        b"\0asm\x01\0\0\0"
    );
    assert!(LanguageAddon::load_grammar_wasm(spec, "rust", directory.path()).is_err());
    assert!(matches!(
        LanguageAddon::parse(spec, build_go_archive("rust", &[])?),
        Err(AddonError::Invalid(_))
    ));
    LanguageAddon::remove(spec, directory.path())?;
    assert!(LanguageAddon::load(spec, directory.path())?.is_none());
    assert!(LanguageAddon::load_metadata(spec, directory.path())?.is_none());
    LanguageAddon::remove(spec, directory.path())?;
    Ok(())
}

#[test]
fn optional_svg_icons_are_loaded_and_validated() -> Result<(), AddonError> {
    let directory = tempfile::tempdir()?;
    let spec =
        AddonSpec::for_language(LanguageId::Go).ok_or(AddonError::Invalid("missing Go entry"))?;
    let dark = b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>";
    let light = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect/></svg>";
    let archive = build_go_archive("go", &[("icon.svg", dark), ("icon-light.svg", light)])?;
    let addon = LanguageAddon::from_release(spec, archive, "1.0.0")?;
    let expected = AddonIcons {
        default: Some(dark.to_vec()),
        light: Some(light.to_vec()),
    };
    assert_eq!(addon.icons, expected);
    addon.save(spec, directory.path())?;
    let metadata = LanguageAddon::load_metadata(spec, directory.path())?
        .ok_or(AddonError::Invalid("missing metadata"))?;
    assert_eq!(metadata.icons, expected);

    let invalid = build_go_archive("go", &[("icon.svg", b"not an svg")])?;
    assert!(matches!(
        LanguageAddon::parse(spec, invalid),
        Err(AddonError::Invalid(_))
    ));

    let oversized = vec![b' '; super::MAX_ICON_BYTES + 1];
    let too_large = build_go_archive("go", &[("icon.svg", &oversized)])?;
    assert!(matches!(
        LanguageAddon::parse(spec, too_large),
        Err(AddonError::TooLarge)
    ));
    Ok(())
}

#[test]
fn stylesheet_dialects_use_their_own_packages() {
    let id = |language| AddonSpec::for_language(language).map(|spec| spec.id);
    assert_eq!(id(LanguageId::Css), Some("css"));
    assert_eq!(id(LanguageId::Less), Some("less"));
    assert_eq!(id(LanguageId::Scss), Some("scss"));
}

#[test]
fn all_code_languages_have_a_package() {
    for &language in ALL_LANGUAGES {
        assert_eq!(
            AddonSpec::for_language(language).is_some(),
            language != LanguageId::PlainText
        );
    }
}
