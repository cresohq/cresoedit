use super::install_spec;
use crate::tool_install::{InstallSpec, Installer};

/// Every tool `formatter_command` can run.
const TOOLS: [&str; 7] = [
    "biome",
    "prettier",
    "ruff",
    "shfmt",
    "clang-format",
    "rustfmt",
    "gofmt",
];

#[test]
fn every_formatter_tool_has_an_install_command_and_page() {
    for tool in TOOLS {
        let spec = install_spec(tool);
        assert!(spec.is_some(), "no install command for {tool}");
        if let Some(spec) = spec {
            assert_eq!(spec.tools, [tool]);
            assert!(spec.docs_url.starts_with("https://"), "{tool}");
            assert!(!spec.args.is_empty(), "{tool}");
        }
    }
    assert_eq!(install_spec("unknown-formatter"), None);
}

#[test]
fn install_commands_use_homebrew_except_rustfmt() {
    let command = |tool| install_spec(tool).map(InstallSpec::command_line);
    assert_eq!(command("biome").as_deref(), Some("brew install biome"));
    assert_eq!(
        command("prettier").as_deref(),
        Some("brew install prettier")
    );
    assert_eq!(command("ruff").as_deref(), Some("brew install ruff"));
    assert_eq!(command("shfmt").as_deref(), Some("brew install shfmt"));
    assert_eq!(
        command("clang-format").as_deref(),
        Some("brew install clang-format")
    );
    assert_eq!(
        command("rustfmt").as_deref(),
        Some("rustup component add rustfmt")
    );
    // gofmt ships with Go.
    assert_eq!(command("gofmt").as_deref(), Some("brew install go"));
    assert_eq!(install_spec("gofmt").map(|spec| spec.package), Some("Go"));
    assert_eq!(
        install_spec("rustfmt").map(|spec| spec.installer),
        Some(Installer::Rustup)
    );
}
