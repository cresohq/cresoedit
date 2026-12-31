use std::path::Path;

use creso_core::language_addons::{LanguageAddon, Pack};
use creso_core::{Document, DocumentId, LanguageId};
use creso_projects::extract_file_symbols;

use super::super::{activate_package, disable_grammar, load_package_lazy};

#[test]
fn offers_latest_language_once_and_waits_for_local_inventory()
-> Result<(), Box<dyn std::error::Error>> {
    use super::super::LanguageAddons;
    use creso_core::language_addons::LanguageDefinition;

    let old = Pack::describe("example", None)?;
    let new = Pack::describe(
        "example",
        Some(&LanguageDefinition {
            name: "Example".into(),
            extensions: vec!["exm".into()],
            ..LanguageDefinition::default()
        }),
    )?;
    let mut store = LanguageAddons {
        extra: LanguageAddons::offers([new, old].into_iter()),
        ..LanguageAddons::default()
    };
    assert_eq!(store.specs().filter(|spec| spec.id == "example").count(), 1);
    assert_eq!(store.suggested(Path::new("program.EXM")), Some(new.spec()));
    assert_eq!(store.suggested(Path::new("program.example")), None);
    assert!(!store.status("example").can_install());
    store.ready = true;
    assert!(store.status("example").can_install());
    Ok(())
}

#[test]
#[ignore = "requires gleam.zip built from the recipe in addons/README.md"]
fn dynamic_pack_lifecycle() -> Result<(), Box<dyn std::error::Error>> {
    let path = Path::new("square.gleam");
    let source = "pub fn square(n: Int) -> Int { n * n }\n";
    let mut doc = Document::new_at_path(DocumentId::new(1), path.into());
    doc.sync_content(source);
    assert_eq!(doc.language(), LanguageId::PlainText);
    let archives = std::env::var_os("CRESO_ADDON_DIR").ok_or("missing archive directory")?;
    let pack = Pack::discover(Path::new(&archives))?
        .into_iter()
        .find(|pack| pack.spec().id == "gleam")
        .ok_or("missing gleam.zip")?;
    let spec = pack.spec();
    let dir = tempfile::tempdir()?;
    let package = LanguageAddon::load(spec, Path::new(&archives))?.ok_or("missing package")?;
    let project = tempfile::tempdir()?;
    std::fs::write(project.path().join(path), source)?;
    let find_square = || {
        creso_projects::SymbolIndex::build_for_project(project.path(), false)
            .search_symbols("square", 10)
    };
    let version = activate_package(package, Some((spec, dir.path())))?;
    for restart in [false, true] {
        if restart {
            let local = Pack::discover(dir.path())?;
            assert_eq!(local, [pack]);
            assert_eq!(
                load_package_lazy(spec, dir.path())?.as_ref(),
                Some(&version)
            );
        }
        assert!(doc.refresh_pack_language());
        assert_eq!(doc.language(), LanguageId::Pack(pack));
        let mut highlighter = super::SyntaxHighlighter::new(doc.language().syntax_key());
        assert!(highlighter.update(None, &source.into(), None));
        assert!(
            highlighter
                .tree()
                .is_some_and(|tree| !tree.root_node().has_error())
        );
        assert!(
            highlighter
                .styles(&(0..source.len()), &super::TestColors)
                .iter()
                .any(|(_, style)| style.color.is_some())
        );
        let symbols = extract_file_symbols(path, "square.gleam", doc.language(), source);
        assert_eq!(symbols.len(), 1);
        assert_eq!(find_square().len(), 1);
        assert_eq!(
            symbols.first().map(|symbol| symbol.name.as_str()),
            Some("square")
        );
        if restart {
            LanguageAddon::remove(spec, dir.path())?;
            assert_eq!(Pack::discover(dir.path())?, Vec::<&Pack>::new());
        }
        Pack::deactivate(spec.id);
        creso_projects::set_pack_symbol_query(spec.id, None);
        disable_grammar(spec.id);
        assert_eq!(find_square(), Vec::<creso_projects::SymbolDef>::new());
        assert!(doc.refresh_pack_language());
        assert_eq!(doc.language(), LanguageId::PlainText);
        assert_eq!(doc.text(), source);
        assert!(doc.is_dirty());
    }
    Ok(())
}
