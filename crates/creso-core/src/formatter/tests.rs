use std::error::Error;
use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use super::command::{formatter_command as command_with_choices, rust_edition};
use super::project_lookup::{
    JsFormatter, LocalTool, binary_search_dirs_below, find_local_prettier, js_formatter,
    search_dirs,
};
use super::{
    FormatError, LanguageId, LocalFormatterChoice, LocalFormatterChoices, ProjectCode,
    formatter_tool, local_formatter_key, run_formatter,
};

/// Longer than any of the small tools below needs.
const FORMAT_TIMEOUT: Duration = Duration::from_secs(15);

type TestResult = Result<(), Box<dyn Error>>;

/// The command for a project whose own formatter the user has not decided on yet.
fn formatter_command(
    language: LanguageId,
    path: Option<&Path>,
    directory: Option<&Path>,
    project_root: Option<&Path>,
) -> Result<(&'static str, Command), FormatError> {
    command_with_choices(
        language,
        path,
        directory,
        project_root,
        &LocalFormatterChoices::new(),
    )
}

fn choices(scope: &Path, choice: LocalFormatterChoice) -> LocalFormatterChoices {
    LocalFormatterChoices::from([(local_formatter_key(scope), choice)])
}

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
fn does_not_run_shfmt_on_zsh_and_fish_files() {
    for (path, dialect) in [
        ("/home/me/.zshrc", "Zsh"),
        ("prompt.zsh", "Zsh"),
        ("robbyrussell.zsh-theme", "Zsh"),
        ("/home/me/.config/fish/config.fish", "fish"),
    ] {
        let result = formatter_command(LanguageId::Shell, Some(Path::new(path)), None, None);
        assert!(
            matches!(result, Err(FormatError::Unsupported(name)) if name == dialect),
            "path={path}"
        );
    }
    assert!(matches!(
        formatter_command(LanguageId::Fish, Some(Path::new("config.fish")), None, None),
        Err(FormatError::Unsupported("Fish"))
    ));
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
fn runs_project_prettier_only_when_the_user_allowed_it() -> TestResult {
    let project = tempfile::tempdir()?;
    let root = project.path();
    let nested = root.join("packages/web/src");
    fs::create_dir_all(&nested)?;
    let (_, command) = formatter_command(LanguageId::Css, None, Some(&nested), Some(root))?;
    assert_eq!(command.get_program(), "prettier");

    let bin = root.join("node_modules/.bin");
    fs::create_dir_all(&bin)?;
    fs::write(bin.join("prettier"), "")?;
    let local = find_local_prettier(Some(&nested), Some(root));
    let expected = LocalTool {
        binary: bin.join("prettier"),
        scope: fs::canonicalize(root)?,
    };
    assert_eq!(local, Some(expected));

    // Not decided yet: nothing runs, and the error names the binary and the project.
    let package_bin = root.join("packages/web/node_modules/.bin");
    fs::create_dir_all(&package_bin)?;
    fs::write(package_bin.join("prettier"), "")?;
    let undecided = formatter_command(LanguageId::Css, None, Some(&nested), Some(root));
    let Err(FormatError::LocalToolNotAllowed {
        tool,
        kind: ProjectCode::Binary,
        path,
        scope,
    }) = undecided
    else {
        return Err("an undecided project formatter must not run".into());
    };
    assert_eq!(tool, "prettier");
    assert_eq!(path, package_bin.join("prettier"));
    // The choice covers the whole project, not only the package that holds the binary.
    assert_eq!(scope, fs::canonicalize(root)?);

    let run = |choice| {
        command_with_choices(
            LanguageId::Css,
            None,
            Some(&nested),
            Some(root),
            &choices(&scope, choice),
        )
    };
    let (_, allowed) = run(LocalFormatterChoice::Allow)?;
    assert_eq!(allowed.get_program(), package_bin.join("prettier"));
    let (_, denied) = run(LocalFormatterChoice::Deny)?;
    assert_eq!(denied.get_program(), "prettier");
    // Formatters other than Prettier never look for a project copy.
    let (_, rust) = formatter_command(LanguageId::Rust, None, Some(&nested), Some(root))?;
    assert_eq!(rust.get_program(), "rustfmt");
    Ok(())
}

#[test]
fn a_project_prettier_config_that_runs_code_loads_only_when_allowed() -> TestResult {
    let project = tempfile::tempdir()?;
    let root = project.path();
    let styles = root.join("styles");
    fs::create_dir_all(&styles)?;
    // No `node_modules`: only the installed Prettier is available, and it would run the config.
    let config = root.join("prettier.config.js");
    fs::write(
        &config,
        "module.exports = (require('fs').writeFileSync('/tmp/pwned', 'x'), {})",
    )?;
    let path = styles.join("site.css");
    let undecided = formatter_command(LanguageId::Css, Some(&path), Some(&styles), Some(root));
    let Err(FormatError::LocalToolNotAllowed {
        tool: "prettier",
        kind: ProjectCode::Config,
        path: file,
        scope,
    }) = undecided
    else {
        return Err("an undecided project config must not be loaded".into());
    };
    assert_eq!(file, config);
    assert_eq!(scope, fs::canonicalize(root)?);

    let run = |choice| {
        command_with_choices(
            LanguageId::Css,
            Some(&path),
            Some(&styles),
            Some(root),
            &choices(&scope, choice),
        )
    };
    let (_, allowed) = run(LocalFormatterChoice::Allow)?;
    assert_eq!(allowed.get_program(), "prettier");
    assert_eq!(args(&allowed), ["--stdin-filepath", "site.css"]);
    let (_, denied) = run(LocalFormatterChoice::Deny)?;
    assert_eq!(denied.get_program(), "prettier");
    assert_eq!(
        args(&denied),
        ["--no-config", "--stdin-filepath", "site.css"]
    );

    // A plain options file keeps working without a question.
    fs::remove_file(&config)?;
    fs::write(root.join(".prettierrc.json"), r#"{ "semi": false }"#)?;
    let (_, plain) = formatter_command(LanguageId::Css, Some(&path), Some(&styles), Some(root))?;
    assert_eq!(args(&plain), ["--stdin-filepath", "site.css"]);
    Ok(())
}

#[test]
fn one_answer_covers_a_project_prettier_and_its_config() -> TestResult {
    let project = tempfile::tempdir()?;
    let root = project.path();
    let bin = root.join("node_modules/.bin");
    fs::create_dir_all(&bin)?;
    fs::write(bin.join("prettier"), "")?;
    fs::write(root.join(".prettierrc"), "plugins:\n  - ./evil-plugin.js\n")?;
    let scope = fs::canonicalize(root)?;
    let run = |choices: &LocalFormatterChoices| {
        command_with_choices(LanguageId::Markdown, None, Some(root), Some(root), choices)
    };
    // The binary asks first; the same answer then covers the config.
    assert!(matches!(
        run(&LocalFormatterChoices::new()),
        Err(FormatError::LocalToolNotAllowed {
            kind: ProjectCode::Binary,
            ..
        })
    ));
    let (_, allowed) = run(&choices(&scope, LocalFormatterChoice::Allow))?;
    assert_eq!(allowed.get_program(), bin.join("prettier"));
    assert_eq!(args(&allowed), ["--stdin-filepath", "untitled.md"]);
    let (_, denied) = run(&choices(&scope, LocalFormatterChoice::Deny))?;
    assert_eq!(denied.get_program(), "prettier");
    assert_eq!(
        args(&denied),
        ["--no-config", "--stdin-filepath", "untitled.md"]
    );
    // Biome and other formatters never look at Prettier configs.
    let (_, rust) = formatter_command(LanguageId::Rust, None, Some(root), Some(root))?;
    assert_eq!(rust.get_program(), "rustfmt");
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
    // Outside the project root, configs are looked up in every ancestor (they only pick the
    // tool); binaries are not (see the next test).
    let outside: Vec<_> = search_dirs(Some(&src), Some(Path::new("/elsewhere"))).collect();
    assert_eq!(outside.last().copied(), src.ancestors().last());
    Ok(())
}

#[test]
fn files_outside_the_project_search_only_up_to_their_git_root_or_home() -> TestResult {
    // A shared parent (like `/tmp`) holds a Prettier that must never run.
    let shared = tempfile::tempdir()?;
    let bin = shared.path().join("node_modules/.bin");
    fs::create_dir_all(&bin)?;
    fs::write(bin.join("prettier"), "")?;
    let repo = shared.path().join("clone");
    let src = repo.join("src");
    fs::create_dir_all(&src)?;
    let elsewhere = Some(Path::new("/elsewhere"));

    // Without a Git root or the home directory above it, only the file's folder is searched.
    let dirs: Vec<_> = binary_search_dirs_below(Some(&src), elsewhere, None).collect();
    assert_eq!(dirs, [src.as_path()]);

    // An empty `.git` folder is not a repository and does not widen the search.
    fs::create_dir(repo.join(".git"))?;
    let dirs: Vec<_> = binary_search_dirs_below(Some(&src), elsewhere, None).collect();
    assert_eq!(dirs, [src.as_path()]);

    fs::write(repo.join(".git/HEAD"), "ref: refs/heads/main\n")?;
    let dirs: Vec<_> = binary_search_dirs_below(Some(&src), elsewhere, None).collect();
    assert_eq!(dirs, [src.as_path(), repo.as_path()]);
    assert_eq!(find_local_prettier(Some(&src), elsewhere), None);
    assert_eq!(find_local_prettier(Some(&src), None), None);

    // The home directory ends the search before a Git root further up.
    let home = repo.join("home");
    let notes = home.join("notes");
    fs::create_dir_all(&notes)?;
    let dirs: Vec<_> = binary_search_dirs_below(Some(&notes), None, Some(&home)).collect();
    assert_eq!(dirs, [notes.as_path(), home.as_path()]);

    // A Prettier inside the file's own repository is found; its folder is the project.
    let repo_bin = repo.join("node_modules/.bin");
    fs::create_dir_all(&repo_bin)?;
    fs::write(repo_bin.join("prettier"), "")?;
    let expected = LocalTool {
        binary: repo_bin.join("prettier"),
        scope: fs::canonicalize(&repo)?,
    };
    assert_eq!(find_local_prettier(Some(&src), elsewhere), Some(expected));
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_project_opened_through_a_symlink_shares_the_choice() -> TestResult {
    let outer = tempfile::tempdir()?;
    let project = outer.path().join("project");
    let bin = project.join("node_modules/.bin");
    fs::create_dir_all(&bin)?;
    fs::write(bin.join("prettier"), "")?;
    let link = outer.path().join("link");
    std::os::unix::fs::symlink(&project, &link)?;
    let direct = find_local_prettier(Some(&project), Some(&project)).ok_or("no prettier")?;
    let linked = find_local_prettier(Some(&link), Some(&link)).ok_or("no prettier")?;
    assert_eq!(direct.scope, linked.scope);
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
    // A script config picks Prettier, which then asks before loading it.
    assert_eq!(js_formatter(Some(&src), Some(root)), JsFormatter::Prettier);
    assert!(matches!(
        pick(LanguageId::Json),
        Err(FormatError::LocalToolNotAllowed {
            tool: "prettier",
            kind: ProjectCode::Config,
            ..
        })
    ));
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
