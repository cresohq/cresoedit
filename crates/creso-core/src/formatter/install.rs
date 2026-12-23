//! The command that installs each formatter tool, for [`crate::tool_install`] to run.

use crate::tool_install::{InstallSpec, Installer};

const fn homebrew(
    tools: &'static [&'static str],
    package: &'static str,
    args: &'static [&'static str],
    docs_url: &'static str,
) -> InstallSpec {
    InstallSpec {
        tools,
        package,
        installer: Installer::Homebrew,
        args,
        docs_url,
    }
}

const SPECS: &[InstallSpec] = &[
    homebrew(
        &["biome"],
        "Biome",
        &["install", "biome"],
        "https://biomejs.dev/guides/manual-installation/",
    ),
    homebrew(
        &["prettier"],
        "Prettier",
        &["install", "prettier"],
        "https://prettier.io/docs/install",
    ),
    homebrew(
        &["ruff"],
        "Ruff",
        &["install", "ruff"],
        "https://docs.astral.sh/ruff/installation/",
    ),
    homebrew(
        &["shfmt"],
        "shfmt",
        &["install", "shfmt"],
        "https://github.com/mvdan/sh#shfmt",
    ),
    homebrew(
        &["clang-format"],
        "clang-format",
        &["install", "clang-format"],
        "https://clang.llvm.org/docs/ClangFormat.html",
    ),
    homebrew(
        &["gofmt"],
        "Go",
        &["install", "go"],
        "https://go.dev/doc/install",
    ),
    InstallSpec {
        tools: &["rustfmt"],
        package: "rustfmt",
        installer: Installer::Rustup,
        args: &["component", "add", "rustfmt"],
        docs_url: "https://github.com/rust-lang/rustfmt#quick-start",
    },
];

/// How to install `tool`, or `None` for a tool CresoEdit does not know.
#[must_use]
pub fn install_spec(tool: &str) -> Option<&'static InstallSpec> {
    SPECS.iter().find(|spec| spec.tools.contains(&tool))
}

#[cfg(test)]
mod tests;
