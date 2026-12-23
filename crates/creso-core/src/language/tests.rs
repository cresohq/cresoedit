use std::path::Path;

use super::{ALL_LANGUAGES, LanguageId};

#[test]
fn detects_supported_file_types() {
    let cases = [
        ("src/main.rs", LanguageId::Rust),
        ("app/index.ts", LanguageId::TypeScript),
        ("app/App.tsx", LanguageId::Tsx),
        ("scripts/build.mjs", LanguageId::JavaScript),
        ("components/Card.jsx", LanguageId::Jsx),
        ("public/index.php", LanguageId::Php),
        ("views/home.phtml", LanguageId::Php),
        ("scripts/analyze.py", LanguageId::Python),
        ("cmd/app/main.go", LanguageId::Go),
        ("scripts/build.sh", LanguageId::Shell),
        ("scripts/build.bash", LanguageId::Shell),
        (".bashrc", LanguageId::Shell),
        (".zshrc", LanguageId::Shell),
        (".zshenv", LanguageId::Shell),
        (".zprofile", LanguageId::Shell),
        (".zlogin", LanguageId::Shell),
        (".zlogout", LanguageId::Shell),
        ("themes/robbyrussell.zsh-theme", LanguageId::Shell),
        ("functions/prompt.zsh", LanguageId::Shell),
        (".config/fish/config.fish", LanguageId::Shell),
        ("migrations/001.SQL", LanguageId::Sql),
        ("package.json", LanguageId::Json),
        ("tsconfig.jsonc", LanguageId::Json),
        ("Cargo.toml", LanguageId::Toml),
        ("Cargo.lock", LanguageId::Toml),
        ("composer.lock", LanguageId::Json),
        (".github/workflows/ci.yml", LanguageId::Yaml),
        ("README.md", LanguageId::Markdown),
        ("index.html", LanguageId::Html),
        ("styles/app.css", LanguageId::Css),
        ("styles/app.pcss", LanguageId::Css),
        ("styles/app.postcss", LanguageId::Css),
        ("styles/theme.less", LanguageId::Less),
        ("styles/_mixins.scss", LanguageId::Scss),
        ("styles/THEME.SCSS", LanguageId::Scss),
        // No grammar yet: indented Sass and Stylus stay plain text.
        ("styles/theme.sass", LanguageId::PlainText),
        ("styles/theme.styl", LanguageId::PlainText),
        ("icons/logo.svg", LanguageId::Html),
        ("pom.xml", LanguageId::Xml),
        ("i18n/messages.xlf", LanguageId::Xliff),
        ("locale/Messages.XLF", LanguageId::Xliff),
        ("catalog.xliff", LanguageId::Xliff),
        ("NOTES.TXT", LanguageId::PlainText),
        ("Makefile", LanguageId::Make),
        ("GNUmakefile", LanguageId::Make),
        ("rules/common.mk", LanguageId::Make),
        ("src/main.c", LanguageId::C),
        ("include/common.h", LanguageId::C),
        ("src/Main.C", LanguageId::Cpp),
        ("include/fmt.hpp", LanguageId::Cpp),
        ("src/main.ixx", LanguageId::Cpp),
        ("src/Program.cs", LanguageId::CSharp),
        ("src/Main.java", LanguageId::Java),
        ("src/Main.kt", LanguageId::Kotlin),
        ("build.gradle.kts", LanguageId::Kotlin),
        ("Sources/App.swift", LanguageId::Swift),
        ("app/main.rb", LanguageId::Ruby),
        ("Gemfile", LanguageId::Ruby),
        ("Rakefile", LanguageId::Ruby),
        ("init.lua", LanguageId::Lua),
        ("src/main.zig", LanguageId::Zig),
        ("build.zig.zon", LanguageId::Zig),
        ("container/Dockerfile", LanguageId::Dockerfile),
        ("Dockerfile.dev", LanguageId::Dockerfile),
        ("backend.dockerfile", LanguageId::Dockerfile),
        ("Containerfile", LanguageId::Dockerfile),
        ("infra/main.tf", LanguageId::Hcl),
        ("infra/local.tfvars", LanguageId::Hcl),
        ("infra/.terraform.lock.hcl", LanguageId::Hcl),
        ("infra/main.tf.json", LanguageId::Json),
        ("CMakeLists.txt", LanguageId::Cmake),
        ("cmake/config.cmake", LanguageId::Cmake),
    ];

    for (path, expected) in cases {
        assert_eq!(
            LanguageId::from_path(Path::new(path)),
            expected,
            "path={path}"
        );
    }
}

#[test]
fn handles_uppercase_extensions() {
    assert_eq!(
        LanguageId::from_path(Path::new("INDEX.PHP")),
        LanguageId::Php
    );
    assert_eq!(
        LanguageId::from_path(Path::new("MAIN.RS")),
        LanguageId::Rust
    );
}

#[test]
fn maps_stylesheet_vscode_ids() {
    let cases = [
        ("css", Some(LanguageId::Css)),
        ("postcss", Some(LanguageId::Css)),
        ("less", Some(LanguageId::Less)),
        ("SCSS", Some(LanguageId::Scss)),
        ("sass", None),
        ("stylus", None),
    ];
    for (id, expected) in cases {
        assert_eq!(LanguageId::from_vscode_id(id), expected, "id={id}");
    }
}

#[test]
fn stylesheet_dialects_have_their_own_name_and_grammar() {
    assert_eq!(LanguageId::Less.display_name(), "LESS");
    assert_eq!(LanguageId::Scss.display_name(), "SCSS");
    assert_eq!(LanguageId::Less.syntax_key(), "less");
    assert_eq!(LanguageId::Scss.syntax_key(), "scss");
    assert!(ALL_LANGUAGES.contains(&LanguageId::Less));
    assert!(ALL_LANGUAGES.contains(&LanguageId::Scss));
}

#[test]
fn cycling_languages_visits_all_and_wraps() {
    let mut current = LanguageId::Rust;
    for _ in 0..ALL_LANGUAGES.len() {
        assert_ne!(current.display_name(), "");
        assert_ne!(current.syntax_key(), "");
        current = current.next();
    }
    assert_eq!(current, LanguageId::Rust);
}
