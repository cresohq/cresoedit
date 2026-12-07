use std::error::Error;
use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use std::process::Command;

use super::command::{formatter_command, rust_edition};
use super::project_lookup::{JsFormatter, find_local_prettier, js_formatter, search_dirs};
use super::{FORMAT_TIMEOUT, FormatError, LanguageId, formatter_tool, run_formatter};

type TestResult = Result<(), Box<dyn Error>>;

fn args(command: &Command) -> Vec<&OsStr> {
    command.get_args().collect()
}

#[test]
fn uses_file_kind_for_stdin_and_honors_manual_language_selection() -> TestResult {
    for (language, filename, expected) in [
        (LanguageId::Json, "config.jsonc", "config.jsonc"),
        (LanguageId::Tsx, "scratch.txt", "untitled.tsx"),
        (LanguageId::Shell, ".bashrc", ".bashrc"),
        (LanguageId::Json, "composer.lock", "composer.json"),
    ] {
        let (_, command) = formatter_command(language, Some(Path::new(filename)), None, None)?;
        assert_eq!(command.get_args().last(), Some(expected.as_ref()));
    }
    assert!(matches!(
        formatter_command(LanguageId::Sql, None, None, None),
        Err(FormatError::Unsupported("SQL"))
    ));
    Ok(())
}

#[test]
fn formats_c_and_cpp_with_clang_format_and_the_file_name() -> TestResult {
    for (language, path, expected) in [
        (
            LanguageId::C,
            Some("/src/main.c"),
            "--assume-filename=main.c",
        ),
        (LanguageId::C, Some("/src/api.h"), "--assume-filename=api.h"),
        (
            LanguageId::Cpp,
            Some("/src/app.cpp"),
            "--assume-filename=app.cpp",
        ),
        (LanguageId::Cpp, None, "--assume-filename=untitled.cpp"),
        (
            LanguageId::C,
            Some("/notes.txt"),
            "--assume-filename=untitled.c",
        ),
    ] {
        let (tool, command) = formatter_command(language, path.map(Path::new), None, None)?;
        assert_eq!(tool, "clang-format");
        assert_eq!(command.get_program(), "clang-format");
        assert_eq!(args(&command), [expected]);
    }
    Ok(())
}

#[test]
fn formats_web_documents_with_prettier_and_the_file_name() -> TestResult {
    let empty = tempfile::tempdir()?;
    for (language, filename, expected) in [
        (LanguageId::Css, "site.css", "site.css"),
        (LanguageId::Css, "theme.pcss", "theme.pcss"),
        (LanguageId::Css, "theme.scss", "untitled.css"),
        (LanguageId::Scss, "theme.scss", "theme.scss"),
        (LanguageId::Scss, "notes.txt", "untitled.scss"),
        (LanguageId::Less, "theme.less", "theme.less"),
        (LanguageId::Less, "notes.txt", "untitled.less"),
        (LanguageId::Html, "index.html", "index.html"),
        (LanguageId::Html, "icon.svg", "icon.html"),
        (LanguageId::Markdown, "README.md", "README.md"),
        (LanguageId::Yaml, "ci.yml", "ci.yml"),
        (LanguageId::Yaml, "notes.txt", "untitled.yaml"),
        (LanguageId::Css, "icon.svg", "untitled.css"),
    ] {
        let path = empty.path().join(filename);
        let (tool, command) = formatter_command(
            language,
            Some(&path),
            Some(empty.path()),
            Some(empty.path()),
        )?;
        assert_eq!(tool, "prettier");
        assert_eq!(args(&command), ["--stdin-filepath", expected]);
    }
    Ok(())
}

#[test]
fn prefers_project_prettier_over_path() -> TestResult {
    let project = tempfile::tempdir()?;
    let nested = project.path().join("packages/web/src");
    fs::create_dir_all(&nested)?;
    let (_, command) =
        formatter_command(LanguageId::Css, None, Some(&nested), Some(project.path()))?;
    assert_eq!(command.get_program(), "prettier");

    let bin = project.path().join("node_modules/.bin");
    fs::create_dir_all(&bin)?;
    fs::write(bin.join("prettier"), "")?;
    let local = find_local_prettier(Some(&nested), Some(project.path()));
    assert_eq!(local.as_deref(), Some(bin.join("prettier").as_path()));

    let package_bin = project.path().join("packages/web/node_modules/.bin");
    fs::create_dir_all(&package_bin)?;
    fs::write(package_bin.join("prettier"), "")?;
    let (_, command) =
        formatter_command(LanguageId::Css, None, Some(&nested), Some(project.path()))?;
    assert_eq!(command.get_program(), package_bin.join("prettier"));
    Ok(())
}

#[test]
fn local_prettier_search_stops_at_the_project_root() -> TestResult {
    let outer = tempfile::tempdir()?;
    let bin = outer.path().join("node_modules/.bin");
    fs::create_dir_all(&bin)?;
    fs::write(bin.join("prettier"), "")?;
    let project = outer.path().join("project");
    let src = project.join("src");
    fs::create_dir_all(&src)?;
    assert_eq!(find_local_prettier(Some(&src), Some(&project)), None);
    let dirs: Vec<_> = search_dirs(Some(&src), Some(&project)).collect();
    assert_eq!(dirs, [src.as_path(), project.as_path()]);
    // Outside the project root, every ancestor is searched.
    assert!(find_local_prettier(Some(&src), Some(Path::new("/elsewhere"))).is_some());
    Ok(())
}

#[test]
fn project_config_picks_biome_or_prettier_for_scripts_and_json() -> TestResult {
    let project = tempfile::tempdir()?;
    let root = project.path();
    let src = root.join("src");
    fs::create_dir_all(&src)?;
    let pick = |language| -> Result<&'static str, FormatError> {
        Ok(formatter_command(language, None, Some(&src), Some(root))?.0)
    };

    assert_eq!(js_formatter(Some(&src), Some(root)), JsFormatter::Biome);
    fs::write(root.join("package.json"), r#"{"name":"app"}"#)?;
    assert_eq!(pick(LanguageId::TypeScript)?, "biome");

    fs::write(root.join("package.json"), r#"{"prettier":{"semi":false}}"#)?;
    for language in [
        LanguageId::JavaScript,
        LanguageId::Jsx,
        LanguageId::TypeScript,
        LanguageId::Tsx,
        LanguageId::Json,
    ] {
        assert_eq!(pick(language)?, "prettier");
    }
    let (_, command) = formatter_command(
        LanguageId::Tsx,
        Some(&src.join("App.tsx")),
        Some(&src),
        Some(root),
    )?;
    assert_eq!(args(&command), ["--stdin-filepath", "App.tsx"]);

    // A Biome config in the same directory wins over Prettier.
    fs::write(root.join("biome.jsonc"), "{}")?;
    assert_eq!(pick(LanguageId::JavaScript)?, "biome");
    // The nearest config wins.
    fs::write(src.join(".prettierrc.yaml"), "semi: false\n")?;
    assert_eq!(pick(LanguageId::JavaScript)?, "prettier");
    fs::remove_file(src.join(".prettierrc.yaml"))?;
    fs::write(src.join("prettier.config.mjs"), "export default {};\n")?;
    assert_eq!(pick(LanguageId::Json)?, "prettier");
    Ok(())
}

#[test]
fn missing_tool_names_the_formatter() {
    let mut command = Command::new("creso-missing-prettier-for-tests");
    assert!(matches!(
        run_formatter("prettier", &mut command, "a", FORMAT_TIMEOUT),
        Err(FormatError::MissingTool("prettier"))
    ));
    assert_eq!(
        FormatError::MissingTool("clang-format").to_string(),
        "clang-format not found. Install it to format this file."
    );
}

#[test]
fn detects_cargo_edition_for_workspace_members_and_legacy_packages() -> TestResult {
    let workspace = tempfile::tempdir()?;
    let member = workspace.path().join("member");
    fs::create_dir(&member)?;
    fs::write(
        workspace.path().join("Cargo.toml"),
        "[workspace.package]\nedition = '2021'\n",
    )?;
    fs::write(
        member.join("Cargo.toml"),
        "[package]\nedition.workspace = true\n",
    )?;
    assert_eq!(rust_edition(Some(&member)), "2021");
    fs::write(member.join("Cargo.toml"), "[package]\nname = 'member'\n")?;
    assert_eq!(rust_edition(Some(&member)), "2015");
    assert_eq!(rust_edition(None), "2024");
    Ok(())
}

#[cfg(unix)]
#[test]
fn reads_large_buffers_and_rejects_failed_or_empty_output() -> Result<(), FormatError> {
    let source = "// 🦀\n".repeat(16_384);
    assert_eq!(
        run_formatter("cat", &mut Command::new("cat"), &source, FORMAT_TIMEOUT)?,
        source
    );
    assert!(matches!(
        run_formatter("false", &mut Command::new("false"), &source, FORMAT_TIMEOUT),
        Err(FormatError::Failed { .. })
    ));
    assert!(matches!(
        run_formatter("true", &mut Command::new("true"), &source, FORMAT_TIMEOUT),
        Err(FormatError::Failed { .. })
    ));
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_missing_rustup_component_counts_as_a_missing_tool() {
    let mut command = Command::new("sh");
    command.args([
        "-c",
        "echo \"error: 'rustfmt' is not installed for the toolchain 'stable-aarch64-apple-darwin'\" >&2; exit 1",
    ]);
    assert!(matches!(
        run_formatter("rustfmt", &mut command, "fn main() {}\n", FORMAT_TIMEOUT),
        Err(FormatError::MissingTool("rustfmt"))
    ));
}

#[test]
fn names_the_default_formatter_per_language() {
    assert_eq!(formatter_tool(LanguageId::Rust), Some("rustfmt"));
    assert_eq!(formatter_tool(LanguageId::Tsx), Some("biome"));
    assert_eq!(formatter_tool(LanguageId::Cpp), Some("clang-format"));
    assert_eq!(formatter_tool(LanguageId::Css), Some("prettier"));
    assert_eq!(formatter_tool(LanguageId::Less), Some("prettier"));
    assert_eq!(formatter_tool(LanguageId::Scss), Some("prettier"));
    assert_eq!(formatter_tool(LanguageId::Sql), None);
}

#[cfg(unix)]
#[test]
fn stops_formatters_that_exceed_the_timeout() {
    let mut command = Command::new("sleep");
    command.arg("5");
    assert!(matches!(
        run_formatter(
            "sleep",
            &mut command,
            "",
            std::time::Duration::from_millis(50)
        ),
        Err(FormatError::Timeout("sleep"))
    ));
}
