use std::error::Error;
use std::fs;
use std::path::Path;

use creso_core::LanguageId;
use tempfile::tempdir;

use super::{SymbolIndex, SymbolKind, active_symbols_at_line, extract_file_symbols};

#[test]
fn blood_project_indexes_functions_and_types() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("geometry.blood"),
        "priv linear struct Point { x: u32 }\nshareable service Clock {}\n// fn hidden() {}\npub fn square(n: u32) -> u32 { n * n }\n",
    )?;
    let index = SymbolIndex::build_for_project(dir.path(), true);
    assert_eq!(index.symbols_by_name("Point").count(), 1);
    assert_eq!(index.symbols_by_name("square").count(), 1);
    assert_eq!(index.symbols_by_name("Clock").count(), 1);
    assert_eq!(index.total_symbols(), 3);
    Ok(())
}

#[test]
fn php_use_alias_and_psr4_and_this_method_resolve_accurately() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    fs::create_dir_all(dir.path().join("src/Services"))?;
    fs::create_dir_all(dir.path().join("src/Controllers"))?;
    fs::write(
        dir.path().join("composer.json"),
        r#"{"autoload":{"psr-4":{"App\\":"src/"}}}"#,
    )?;

    let service_path = dir.path().join("src/Services/OrderService.php");
    fs::write(
        &service_path,
        "<?php\nnamespace App\\Services;\n\nclass OrderService\n{\n    public function createOrder(): void {}\n}\n",
    )?;

    let ctrl_path = dir.path().join("src/Controllers/OrderController.php");
    let ctrl_src = "<?php\nnamespace App\\Controllers;\n\nuse App\\Services\\OrderService as Orders;\n\nclass OrderController\n{\n    public function store(Orders $svc): void\n    {\n        $this->validate();\n        $svc->createOrder();\n    }\n\n    private function validate(): void {}\n}\n";
    fs::write(&ctrl_path, ctrl_src)?;

    let index = SymbolIndex::build_for_project(dir.path(), true);
    assert!(index.total_symbols() >= 4);

    // 1. Clicking alias `Orders` resolves to `App\Services\OrderService`.
    let alias_offset = ctrl_src
        .find("Orders $svc")
        .ok_or("missing Orders offset")?;
    let (_, hits) = index
        .resolve_definition(
            Some(&ctrl_path),
            ctrl_src,
            alias_offset + 2,
            LanguageId::Php,
        )
        .ok_or("expected alias resolution")?;
    let first = hits.first().ok_or("missing first hit")?;
    assert_eq!(first.path, service_path);
    assert_eq!(first.relative_path, "src/Services/OrderService.php");
    assert_eq!(first.line, 4);
    assert_eq!(first.kind, SymbolKind::Class);

    // 2. Clicking `$this->validate()` resolves to `validate` in OrderController.
    let this_offset = ctrl_src
        .find("validate()")
        .ok_or("missing validate offset")?;
    let (_, method_hits) = index
        .resolve_definition(Some(&ctrl_path), ctrl_src, this_offset + 2, LanguageId::Php)
        .ok_or("expected method resolution")?;
    let method_first = method_hits.first().ok_or("missing method hit")?;
    assert_eq!(method_first.path, ctrl_path);
    assert_eq!(method_first.line, 14);
    assert_eq!(method_first.kind, SymbolKind::Method);

    // 3. Clicking `use App\Services\OrderService` opens OrderService.php.
    let use_offset = ctrl_src
        .find("App\\Services\\OrderService")
        .ok_or("missing use offset")?;
    let (_, use_hits) = index
        .resolve_definition(Some(&ctrl_path), ctrl_src, use_offset + 6, LanguageId::Php)
        .ok_or("expected use resolution")?;
    assert_eq!(use_hits.first().map(|h| &h.path), Some(&service_path));

    // 4. Breadcrumbs inside `store` return `[OrderController, store]`.
    let ctrl_syms = extract_file_symbols(
        &ctrl_path,
        "src/Controllers/OrderController.php",
        LanguageId::Php,
        ctrl_src,
    );
    let chain = active_symbols_at_line(&ctrl_syms, 10);
    let names: Vec<&str> = chain.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["OrderController", "store"]);
    Ok(())
}

#[test]
fn rust_mod_and_ts_relative_import_resolve_files() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let rs_lib = dir.path().join("lib.rs");
    let rs_helper = dir.path().join("helper.rs");
    fs::write(&rs_helper, "pub struct Helper;\n")?;
    let lib_src = "mod helper;\nuse helper::Helper;\n";
    fs::write(&rs_lib, lib_src)?;

    let ts_app = dir.path().join("app.ts");
    let ts_btn = dir.path().join("Button.tsx");
    fs::write(&ts_btn, "export function Button() { return null; }\n")?;
    let app_src = "import { Button } from './Button';\n";
    fs::write(&ts_app, app_src)?;

    let index = SymbolIndex::build_for_project(dir.path(), true);

    let mod_off = lib_src.find("helper;").ok_or("missing mod helper")?;
    let (_, mod_hits) = index
        .resolve_definition(Some(&rs_lib), lib_src, mod_off + 2, LanguageId::Rust)
        .ok_or("expected mod helper target")?;
    assert_eq!(mod_hits.first().map(|h| &h.path), Some(&rs_helper));

    let imp_off = app_src.find("./Button").ok_or("missing ./Button")?;
    let (_, imp_hits) = index
        .resolve_definition(Some(&ts_app), app_src, imp_off + 3, LanguageId::TypeScript)
        .ok_or("expected ./Button target")?;
    assert_eq!(imp_hits.first().map(|h| &h.path), Some(&ts_btn));
    Ok(())
}

#[test]
fn php_vendor_interface_and_typed_parameter_method_resolve_via_composer()
-> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let psr_file = dir
        .path()
        .join("vendor/psr/http-message/src/ServerRequestInterface.php");
    let composer_dir = dir.path().join("vendor/composer");
    fs::create_dir_all(psr_file.parent().ok_or("missing psr parent")?)?;
    fs::create_dir_all(&composer_dir)?;
    fs::write(dir.path().join(".gitignore"), "vendor/\n")?;
    fs::write(
        &psr_file,
        "<?php\nnamespace Psr\\Http\\Message;\n\ninterface ServerRequestInterface\n{\n    public function getQueryParams();\n}\n",
    )?;
    fs::write(
        composer_dir.join("autoload_psr4.php"),
        "<?php\n$vendorDir = dirname(__DIR__);\n$baseDir = dirname($vendorDir);\nreturn array(\n    'Psr\\\\Http\\\\Message\\\\' => array($vendorDir . '/psr/http-message/src'),\n);\n",
    )?;

    let app_file = dir.path().join("src/UrlResolver.php");
    fs::create_dir_all(app_file.parent().ok_or("missing src parent")?)?;
    let app_src = "<?php\nnamespace App;\n\nuse Psr\\Http\\Message\\ServerRequestInterface;\n\nclass UrlResolver\n{\n    public static function resolveRequestUrl(ServerRequestInterface $request): string\n    {\n        $params = $request->getQueryParams();\n        return '';\n    }\n}\n";
    fs::write(&app_file, app_src)?;

    let index = SymbolIndex::build_for_project(dir.path(), true);

    // Clicking `ServerRequestInterface` in the signature resolves into `vendor/` with exact line.
    let iface_off = app_src
        .find("ServerRequestInterface $request")
        .ok_or("missing ServerRequestInterface")?;
    let (_, hits) = index
        .resolve_definition(Some(&app_file), app_src, iface_off + 5, LanguageId::Php)
        .ok_or("expected vendor interface resolution")?;
    let first = hits.first().ok_or("missing interface hit")?;
    assert_eq!(first.path, psr_file);
    assert_eq!(
        first.relative_path,
        "vendor/psr/http-message/src/ServerRequestInterface.php"
    );
    assert_eq!(first.line, 4);
    assert_eq!(first.kind, SymbolKind::Interface);

    // Clicking `$request->getQueryParams()` resolves to the method on ServerRequestInterface.
    let method_off = app_src
        .find("getQueryParams")
        .ok_or("missing getQueryParams")?;
    let (_, m_hits) = index
        .resolve_definition(Some(&app_file), app_src, method_off + 3, LanguageId::Php)
        .ok_or("expected vendor method resolution")?;
    let m_first = m_hits.first().ok_or("missing method hit")?;
    assert_eq!(m_first.path, psr_file);
    assert_eq!(m_first.line, 6);
    assert_eq!(m_first.kind, SymbolKind::Method);

    // Clicking `$request` resolves to its type (`ServerRequestInterface`), and clicking
    // an untyped variable `$params` does not show unrelated project methods.
    let var_off = app_src
        .find("$request->getQueryParams")
        .ok_or("missing $request")?;
    let (_, var_hits) = index
        .resolve_definition(Some(&app_file), app_src, var_off + 2, LanguageId::Php)
        .ok_or("expected typed variable resolution")?;
    assert_eq!(var_hits.first().map(|h| &h.path), Some(&psr_file));

    let untyped_off = app_src.find("$params").ok_or("missing $params")?;
    assert!(
        index
            .resolve_definition(Some(&app_file), app_src, untyped_off + 2, LanguageId::Php)
            .is_none()
    );
    Ok(())
}

#[test]
fn markdown_and_cross_language_words_do_not_resolve_code_symbols() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let php_file = dir.path().join("Language.php");
    let md_file = dir.path().join("FEATURES.md");
    let ts_file = dir.path().join("app.ts");
    fs::write(&php_file, "<?php\nclass Language {}\n")?;
    let md_src = "# Features\n\nLanguage support works out of the box.\n";
    fs::write(&md_file, md_src)?;
    let ts_src = "const label = Language;\n";
    fs::write(&ts_file, ts_src)?;

    let index = SymbolIndex::build_for_project(dir.path(), true);

    // Markdown prose must never link words like "Language" to code symbols.
    let md_off = md_src.find("Language").ok_or("missing Language in md")?;
    assert!(
        index
            .resolve_definition(Some(&md_file), md_src, md_off + 2, LanguageId::Markdown)
            .is_none()
    );

    // TypeScript must not jump to an unrelated PHP class of the same name.
    let ts_off = ts_src.find("Language").ok_or("missing Language in ts")?;
    assert!(
        index
            .resolve_definition(Some(&ts_file), ts_src, ts_off + 2, LanguageId::TypeScript)
            .is_none()
    );
    Ok(())
}

#[test]
fn incremental_update_file_adds_replaces_and_removes_symbols_reusing_slots()
-> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let a = dir.path().join("alpha.rs");
    let b = dir.path().join("beta.rs");
    fs::write(&a, "pub fn first_fn() {}\n")?;
    fs::write(&b, "pub fn second_fn() {}\n")?;

    let mut index = SymbolIndex::build_for_project(dir.path(), true);
    assert_eq!(index.total_symbols(), 2);
    assert_eq!(index.symbols_by_name("first_fn").count(), 1);

    // Modify alpha.rs: old symbol disappears, new symbol appears.
    fs::write(&a, "pub fn renamed_fn() {}\npub struct AlphaData;\n")?;
    index.update_files(std::slice::from_ref(&a));
    assert_eq!(index.total_symbols(), 3);
    assert_eq!(index.symbols_by_name("first_fn").count(), 0);
    assert_eq!(index.symbols_by_name("renamed_fn").count(), 1);
    assert_eq!(index.symbols_by_name("AlphaData").count(), 1);

    // Delete beta.rs: its slot is freed and symbols removed.
    fs::remove_file(&b)?;
    index.update_files(std::slice::from_ref(&b));
    assert_eq!(index.total_symbols(), 2);
    assert_eq!(index.symbols_by_name("second_fn").count(), 0);

    // Add gamma.rs: reuses the freed file slot without unbounded growth.
    let slots_before = index.files.len();
    let c = dir.path().join("gamma.rs");
    fs::write(&c, "pub fn third_fn() {}\n")?;
    index.update_files(&[c]);
    assert_eq!(index.files.len(), slots_before);
    assert_eq!(index.symbols_by_name("third_fn").count(), 1);
    Ok(())
}

#[test]
fn shell_and_fish_functions_are_symbols() {
    for (path, language, source) in [
        (
            "build.sh",
            LanguageId::Shell,
            "function build {\n  make\n}\n",
        ),
        (
            "config.fish",
            LanguageId::Fish,
            "function build\n  make\nend\n",
        ),
    ] {
        let symbols = extract_file_symbols(Path::new(path), path, language, source);
        assert_eq!(symbols.len(), 1, "{path}");
        assert!(
            symbols
                .iter()
                .all(|symbol| &*symbol.name == "build" && symbol.kind == SymbolKind::Function),
            "{path}"
        );
    }
}

#[test]
fn each_language_family_lists_its_types_and_members() {
    use SymbolKind::{Class, Function, Interface, Method, Struct, Type};

    type Expected<'a> = &'a [(&'a str, SymbolKind, usize, Option<&'a str>)];
    let cases: [(&str, LanguageId, &str, Expected<'_>); 4] = [
        (
            "shop.py",
            LanguageId::Python,
            "class Shop:\n    def open(self):\n        pass\n    async def close(self):\n        pass\n\ndef main():\n    pass\n# def hidden():\n",
            &[
                ("Shop", Class, 1, None),
                ("open", Method, 2, Some("Shop")),
                ("close", Method, 4, Some("Shop")),
                ("main", Function, 7, None),
            ],
        ),
        (
            "server.go",
            LanguageId::Go,
            "type Server struct {\n}\ntype Store interface {\n}\ntype ID int\n/*\nfunc hidden() {}\n*/\nfunc (s *Server) Start() error {\n}\nfunc main() {\n}\n",
            &[
                ("Server", Struct, 1, None),
                ("Store", Interface, 3, None),
                ("ID", Type, 5, None),
                ("Start", Method, 9, Some("Server")),
                ("main", Function, 11, None),
            ],
        ),
        (
            "cart.ts",
            LanguageId::TypeScript,
            "export default class Cart {\n  add(item: string): void {\n    if (item) {\n    }\n  }\n}\nexport interface Item {\n}\nexport type Id = string;\nexport const total = (a: number) => a;\nconst limit = 3;\nfunction run() {\n}\n",
            &[
                ("Cart", Class, 1, None),
                ("add", Method, 2, Some("Cart")),
                ("Item", Interface, 7, None),
                ("Id", Type, 9, None),
                ("total", Function, 10, None),
                ("run", Function, 12, None),
            ],
        ),
        (
            "Cart.kt",
            LanguageId::Kotlin,
            "public class Cart {\n    override fun add() {\n    }\n}\ninternal interface Item\n// class Hidden\nval className = 1\n",
            &[
                ("Cart", Class, 1, None),
                ("add", Function, 2, None),
                ("Item", Interface, 5, None),
            ],
        ),
    ];
    for (path, language, source, expected) in cases {
        let symbols = extract_file_symbols(Path::new(path), path, language, source);
        let found: Vec<_> = symbols
            .iter()
            .map(|s| (s.name.as_str(), s.kind, s.line, s.container.as_deref()))
            .collect();
        assert_eq!(found, expected, "{path}");
    }
}
