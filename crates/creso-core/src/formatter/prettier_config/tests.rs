use std::error::Error;
use std::fs;

use super::{ExecutableConfig, data_config_runs_code, find_executable_prettier_config_below};

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn script_configs_run_code_and_plain_options_do_not() -> TestResult {
    for name in [
        ".prettierrc.js",
        ".prettierrc.cjs",
        ".prettierrc.mjs",
        ".prettierrc.ts",
        ".prettierrc.cts",
        ".prettierrc.mts",
        "prettier.config.js",
        "prettier.config.cjs",
        "prettier.config.mjs",
        "prettier.config.ts",
        "prettier.config.cts",
        "prettier.config.mts",
    ] {
        let project = tempfile::tempdir()?;
        let file = project.path().join(name);
        // Even an empty script runs: Prettier imports it.
        fs::write(&file, "")?;
        let found =
            find_executable_prettier_config_below(Some(project.path()), Some(project.path()), None);
        let expected = ExecutableConfig {
            file,
            scope: fs::canonicalize(project.path())?,
        };
        assert_eq!(found, Some(expected), "{name}");
    }
    for (name, text) in [
        (".prettierrc", "semi: false\n"),
        (".prettierrc", "{ \"semi\": false }"),
        (".prettierrc.json", "{\n  \"singleQuote\": true\n}\n"),
        (
            ".prettierrc.yaml",
            "# style\n---\ntabWidth: 4\noverrides:\n",
        ),
        (".prettierrc.toml", "semi = false\n"),
        (".prettierrc.json5", "// style\n{ semi: false }"),
    ] {
        let project = tempfile::tempdir()?;
        fs::write(project.path().join(name), text)?;
        let found =
            find_executable_prettier_config_below(Some(project.path()), Some(project.path()), None);
        assert_eq!(found, None, "{name}: {text}");
    }
    Ok(())
}

#[test]
fn plugins_and_shared_config_names_run_code() {
    for (text, extension) in [
        ("plugins:\n  - prettier-plugin-evil\n", "yaml"),
        ("{ \"plugins\": [\"./plugin.js\"] }", "json"),
        ("plugins = [\"./plugin.js\"]", "toml"),
        (
            "overrides:\n  - files: '*.md'\n    options:\n      plugins: [x]\n",
            "",
        ),
        ("\"@company/prettier-config\"", "json"),
        ("\"@company/prettier-config\"\n", ""),
        ("@company/prettier-config\n", "yml"),
        ("prettier-config-evil", ""),
        ("- semi\n", "yaml"),
        ("/* style */ { semi: false }", "json5"),
        // A comment hides the colon: the document is a shared config name.
        ("prettier-config-evil #: x\n", ""),
        ("prettier-config-evil\t#:\n", "yaml"),
        ("\"prettier-config-evil\" #: x\n", "yml"),
        // Escapes and tags can spell `plugins` without its letters.
        (r#"{ "\u0070lugins": ["./evil.js"] }"#, "json"),
        (r#""\x70lugins": [./evil.js]"#, ""),
        (r#""\u0070lugins" = ["./evil.js"]"#, "toml"),
        ("? !!binary cGx1Z2lucw==\n: [./evil.js]\n", "yaml"),
    ] {
        assert!(data_config_runs_code(text, extension), "{text:?}");
    }
    for (text, extension) in [
        ("", ""),
        ("\"semi\": false\n", "yaml"),
        ("'semi': false\n", "yml"),
        ("printWidth: 100\n", ""),
        ("semi: false # no semicolons\n", "yaml"),
        ("[overrides]\nsemi = true\n", "toml"),
    ] {
        assert!(!data_config_runs_code(text, extension), "{text:?}");
    }
}

#[test]
fn package_manifests_with_shared_configs_or_plugins_run_code() -> TestResult {
    for (manifest, runs_code) in [
        (r#"{ "name": "app" }"#, false),
        (r#"{ "prettier": { "semi": false } }"#, false),
        (r#"{ "prettier": "@company/prettier-config" }"#, true),
        (
            r#"{ "prettier": { "plugins": ["prettier-plugin-x"] } }"#,
            true,
        ),
        ("not json", false),
    ] {
        let project = tempfile::tempdir()?;
        fs::write(project.path().join("package.json"), manifest)?;
        let found =
            find_executable_prettier_config_below(Some(project.path()), Some(project.path()), None);
        assert_eq!(found.is_some(), runs_code, "{manifest}");
    }
    let project = tempfile::tempdir()?;
    fs::write(
        project.path().join("package.yaml"),
        "prettier: \"@company/prettier-config\"\n",
    )?;
    let found =
        find_executable_prettier_config_below(Some(project.path()), Some(project.path()), None);
    assert_eq!(
        found.map(|config| config.file),
        Some(project.path().join("package.yaml"))
    );
    Ok(())
}

#[test]
fn nested_configs_count_for_the_whole_project() -> TestResult {
    let outer = tempfile::tempdir()?;
    let project = outer.path().join("project");
    let package = project.join("packages/web");
    let src = package.join("src");
    fs::create_dir_all(&src)?;
    assert_eq!(
        find_executable_prettier_config_below(Some(&src), Some(&project), None),
        None
    );
    // A package's config counts for the whole project, also behind a plain config nearer by.
    fs::write(src.join(".prettierrc.json"), "{}")?;
    fs::write(package.join(".prettierrc.cjs"), "")?;
    let found = find_executable_prettier_config_below(Some(&src), Some(&project), None);
    let expected = ExecutableConfig {
        file: package.join(".prettierrc.cjs"),
        scope: fs::canonicalize(&project)?,
    };
    assert_eq!(found, Some(expected));
    Ok(())
}

#[test]
fn a_config_above_the_project_counts_when_prettier_would_reach_it() -> TestResult {
    // A project opened at a subfolder of a cloned repository: Prettier walks up to the repository's
    // config when the project has none.
    let repo = tempfile::tempdir()?;
    fs::write(repo.path().join("prettier.config.js"), "")?;
    let project = repo.path().join("packages/web");
    let src = project.join("src");
    fs::create_dir_all(&src)?;
    let found = find_executable_prettier_config_below(Some(&src), Some(&project), None);
    let expected = ExecutableConfig {
        file: repo.path().join("prettier.config.js"),
        scope: fs::canonicalize(&project)?,
    };
    assert_eq!(found, Some(expected));
    // A plain config in between stops Prettier there.
    fs::write(repo.path().join("packages/.prettierrc"), "semi: false\n")?;
    assert_eq!(
        find_executable_prettier_config_below(Some(&src), Some(&project), None),
        None
    );
    // A file outside any project stores the choice for the config's folder.
    let loose = repo.path().join("downloads/repo");
    fs::create_dir_all(&loose)?;
    let home = repo.path();
    let found = find_executable_prettier_config_below(Some(&loose), None, Some(home));
    let expected = ExecutableConfig {
        file: repo.path().join("prettier.config.js"),
        scope: fs::canonicalize(repo.path())?,
    };
    assert_eq!(found, Some(expected));
    Ok(())
}
