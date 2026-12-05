//! Language identification and Tree-sitter syntax key mapping.

use std::path::Path;

/// Supported source-code and markup languages in CresoEdit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LanguageId {
    /// Rust (`.rs`).
    Rust,
    /// TypeScript (`.ts`, `.mts`, `.cts`).
    TypeScript,
    /// TypeScript with JSX (`.tsx`).
    Tsx,
    /// JavaScript (`.js`, `.mjs`, `.cjs`).
    JavaScript,
    /// JavaScript with JSX (`.jsx`).
    Jsx,
    /// PHP (`.php`, `.phtml`).
    Php,
    /// Python (`.py`, `.pyi`).
    Python,
    /// Go (`.go`).
    Go,
    /// Shell scripts (`.sh`, `.bash`) and Bash startup files.
    Shell,
    /// SQL (`.sql`).
    Sql,
    /// JSON / JSONC (`.json`, `.jsonc`).
    Json,
    /// TOML (`.toml`, `Cargo.lock`).
    Toml,
    /// YAML (`.yaml`, `.yml`).
    Yaml,
    /// Markdown (`.md`, `.markdown`, `.mdx`).
    Markdown,
    /// HTML (`.html`, `.htm`).
    Html,
    /// XML (`.xml`).
    Xml,
    /// XLIFF localization interchange (`.xlf`, `.xliff`).
    ///
    /// Uses the XML grammar package for highlighting.
    Xliff,
    /// CSS / SCSS (`.css`, `.scss`).
    Css,
    /// C source and headers.
    C,
    /// C++ source and headers.
    Cpp,
    /// C# (`.cs`, `.csx`).
    CSharp,
    /// Java (`.java`).
    Java,
    /// Kotlin (`.kt`, `.kts`).
    Kotlin,
    /// Swift (`.swift`).
    Swift,
    /// Ruby source, Gemfiles, and related scripts.
    Ruby,
    /// Lua (`.lua`).
    Lua,
    /// Zig (`.zig`, `.zon`).
    Zig,
    /// Dockerfiles and Containerfiles.
    Dockerfile,
    /// Terraform and HCL (`.tf`, `.tfvars`, `.hcl`).
    Hcl,
    /// Makefiles and Make include files.
    Make,
    /// `CMake` scripts and `CMakeLists.txt`.
    Cmake,
    /// Unhighlighted plain text fallback.
    #[default]
    PlainText,
}

/// Ordered list of all supported languages for UI pickers and cycling.
pub const ALL_LANGUAGES: &[LanguageId] = &[
    LanguageId::Rust,
    LanguageId::TypeScript,
    LanguageId::Tsx,
    LanguageId::JavaScript,
    LanguageId::Jsx,
    LanguageId::Php,
    LanguageId::Python,
    LanguageId::Go,
    LanguageId::Shell,
    LanguageId::Sql,
    LanguageId::Json,
    LanguageId::Toml,
    LanguageId::Yaml,
    LanguageId::Markdown,
    LanguageId::Html,
    LanguageId::Xml,
    LanguageId::Xliff,
    LanguageId::Css,
    LanguageId::C,
    LanguageId::Cpp,
    LanguageId::CSharp,
    LanguageId::Java,
    LanguageId::Kotlin,
    LanguageId::Swift,
    LanguageId::Ruby,
    LanguageId::Lua,
    LanguageId::Zig,
    LanguageId::Dockerfile,
    LanguageId::Hcl,
    LanguageId::Make,
    LanguageId::Cmake,
    LanguageId::PlainText,
];

impl LanguageId {
    /// Detects the language of a file from its filename or extension.
    pub fn from_path(path: &Path) -> Self {
        if let Some(file_name) = path.file_name().and_then(|name| name.to_str()) {
            match file_name {
                "Cargo.lock" => return Self::Toml,
                "composer.lock" => return Self::Json,
                ".bashrc" | ".bash_profile" | ".bash_login" | ".bash_logout" => return Self::Shell,
                _ => {}
            }
            if let Some(language) = Self::from_named_build_file(file_name) {
                return language;
            }
        }

        let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
            return Self::PlainText;
        };
        // Uppercase .C and .H are also used as C++ extensions.
        if matches!(ext, "C" | "H") {
            return Self::Cpp;
        }

        match ext.to_ascii_lowercase().as_str() {
            "rs" => Self::Rust,
            "ts" | "mts" | "cts" => Self::TypeScript,
            "tsx" => Self::Tsx,
            "js" | "mjs" | "cjs" => Self::JavaScript,
            "jsx" => Self::Jsx,
            "php" | "php3" | "php4" | "php5" | "phtml" => Self::Php,
            "py" | "pyi" => Self::Python,
            "go" => Self::Go,
            "sh" | "bash" => Self::Shell,
            "sql" => Self::Sql,
            "json" | "jsonc" => Self::Json,
            "toml" => Self::Toml,
            "yml" | "yaml" => Self::Yaml,
            "md" | "markdown" | "mdx" => Self::Markdown,
            // SVG is XML markup; HTML is the closest available grammar.
            "html" | "htm" | "svg" => Self::Html,
            "xml" => Self::Xml,
            "xlf" | "xliff" => Self::Xliff,
            "css" | "scss" => Self::Css,
            "c" | "h" => Self::C,
            "cc" | "cp" | "cpp" | "cxx" | "c++" | "hh" | "hpp" | "hxx" | "h++" | "ipp" | "tpp"
            | "ixx" | "cppm" => Self::Cpp,
            "cs" | "csx" => Self::CSharp,
            "java" => Self::Java,
            "kt" | "kts" => Self::Kotlin,
            "swift" => Self::Swift,
            "rb" | "gemspec" | "rake" | "ru" => Self::Ruby,
            "lua" => Self::Lua,
            "zig" | "zon" => Self::Zig,
            "dockerfile" | "containerfile" => Self::Dockerfile,
            "tf" | "tfvars" | "hcl" => Self::Hcl,
            "mk" | "mak" => Self::Make,
            "cmake" => Self::Cmake,
            _ => Self::PlainText,
        }
    }

    /// Maps a VS Code language identifier (as used in snippet `scope` fields and
    /// snippet file names) to a [`LanguageId`]. Matching ignores ASCII case and
    /// surrounding whitespace; unknown identifiers return `None`.
    pub fn from_vscode_id(id: &str) -> Option<Self> {
        let language = match id.trim().to_ascii_lowercase().as_str() {
            "rust" => Self::Rust,
            "typescript" => Self::TypeScript,
            "typescriptreact" => Self::Tsx,
            "javascript" => Self::JavaScript,
            "javascriptreact" => Self::Jsx,
            "php" => Self::Php,
            "python" => Self::Python,
            "go" => Self::Go,
            "shellscript" | "shell" | "sh" | "bash" => Self::Shell,
            "sql" => Self::Sql,
            "json" | "jsonc" => Self::Json,
            "toml" => Self::Toml,
            "yaml" => Self::Yaml,
            "markdown" | "mdx" => Self::Markdown,
            "html" => Self::Html,
            "xml" => Self::Xml,
            "xliff" => Self::Xliff,
            "css" | "scss" => Self::Css,
            "c" => Self::C,
            "cpp" => Self::Cpp,
            "csharp" => Self::CSharp,
            "java" => Self::Java,
            "kotlin" => Self::Kotlin,
            "swift" => Self::Swift,
            "ruby" => Self::Ruby,
            "lua" => Self::Lua,
            "zig" => Self::Zig,
            "dockerfile" => Self::Dockerfile,
            "terraform" | "hcl" => Self::Hcl,
            "makefile" => Self::Make,
            "cmake" => Self::Cmake,
            "plaintext" => Self::PlainText,
            _ => return None,
        };
        Some(language)
    }

    fn from_named_build_file(name: &str) -> Option<Self> {
        let stem = name.split('.').next()?;
        if stem.eq_ignore_ascii_case("dockerfile") || stem.eq_ignore_ascii_case("containerfile") {
            return Some(Self::Dockerfile);
        }
        if ["makefile", "gnumakefile", "bsdmakefile"]
            .iter()
            .any(|candidate| name.eq_ignore_ascii_case(candidate))
        {
            return Some(Self::Make);
        }
        if name.eq_ignore_ascii_case("cmakelists.txt") {
            return Some(Self::Cmake);
        }
        match name {
            "Gemfile" | "Rakefile" | "Guardfile" | "Podfile" | "Vagrantfile" => Some(Self::Ruby),
            _ => None,
        }
    }

    /// Human-readable label shown in the status bar and pickers.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::TypeScript => "TypeScript",
            Self::Tsx => "TSX",
            Self::JavaScript => "JavaScript",
            Self::Jsx => "JSX",
            Self::Php => "PHP",
            Self::Python => "Python",
            Self::Go => "Go",
            Self::Shell => "Shell",
            Self::Sql => "SQL",
            Self::Json => "JSON",
            Self::Toml => "TOML",
            Self::Yaml => "YAML",
            Self::Markdown => "Markdown",
            Self::Html => "HTML",
            Self::Xml => "XML",
            Self::Xliff => "XLIFF",
            Self::Css => "CSS",
            Self::C => "C",
            Self::Cpp => "C++",
            Self::CSharp => "C#",
            Self::Java => "Java",
            Self::Kotlin => "Kotlin",
            Self::Swift => "Swift",
            Self::Ruby => "Ruby",
            Self::Lua => "Lua",
            Self::Zig => "Zig",
            Self::Dockerfile => "Dockerfile",
            Self::Hcl => "Terraform / HCL",
            Self::Make => "Makefile",
            Self::Cmake => "CMake",
            Self::PlainText => "Plain Text",
        }
    }

    /// Canonical Tree-sitter language identifier consumed by the highlighter.
    pub const fn syntax_key(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::TypeScript => "typescript",
            Self::Tsx => "tsx",
            Self::JavaScript | Self::Jsx => "javascript",
            Self::Php => "php",
            Self::Python => "python",
            Self::Go => "go",
            Self::Shell => "bash",
            Self::Sql => "sql",
            Self::Json => "json",
            Self::Toml => "toml",
            Self::Yaml => "yaml",
            Self::Markdown => "markdown",
            Self::Html => "html",
            Self::Xml | Self::Xliff => "xml",
            Self::Css => "css",
            Self::C => "c",
            Self::Cpp => "cpp",
            Self::CSharp => "csharp",
            Self::Java => "java",
            Self::Kotlin => "kotlin",
            Self::Swift => "swift",
            Self::Ruby => "ruby",
            Self::Lua => "lua",
            Self::Zig => "zig",
            Self::Dockerfile => "dockerfile",
            Self::Hcl => "hcl",
            Self::Make => "make",
            Self::Cmake => "cmake",
            Self::PlainText => "text",
        }
    }

    /// Returns the next language in [`ALL_LANGUAGES`], wrapping around cleanly.
    #[must_use]
    pub fn next(self) -> Self {
        let current_idx = ALL_LANGUAGES
            .iter()
            .position(|lang| *lang == self)
            .unwrap_or(0);
        let next_idx = (current_idx + 1) % ALL_LANGUAGES.len();
        ALL_LANGUAGES
            .get(next_idx)
            .copied()
            .unwrap_or(Self::PlainText)
    }

    /// Returns a short, idiomatic demo snippet for quick visual verification.
    pub const fn sample_snippet(self) -> &'static str {
        match self {
            Self::Rust => concat!(
                "// CresoEdit — Native Rust & GPUI\n",
                "#[derive(Debug, Clone)]\n",
                "pub struct Project {\n",
                "    pub name: String,\n",
                "    pub files: usize,\n",
                "}\n\n",
                "pub fn greet(project: &Project) -> String {\n",
                "    format!(\"Opened {} ({} files)\", project.name, project.files)\n",
                "}\n",
            ),
            Self::TypeScript | Self::Tsx => concat!(
                "// CresoEdit — TypeScript Highlighting\n",
                "export interface WorkspaceConfig {\n",
                "  readonly name: string;\n",
                "  readonly tabs: string[];\n",
                "  readonly darkMode: boolean;\n",
                "}\n\n",
                "export function summarize(cfg: WorkspaceConfig): string {\n",
                "  return `${cfg.name}: ${cfg.tabs.length} tabs`;\n",
                "}\n",
            ),
            Self::Php => concat!(
                "<?php\n",
                "declare(strict_types=1);\n\n",
                "final class ProjectRepository\n",
                "{\n",
                "    /** @param list<string> $projects */\n",
                "    public function __construct(private array $projects = []) {}\n\n",
                "    public function count(): int\n",
                "    {\n",
                "        return count($this->projects);\n",
                "    }\n",
                "}\n",
            ),
            _ => "",
        }
    }
}

#[cfg(test)]
mod tests {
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
    fn cycling_languages_visits_all_and_wraps() {
        let mut current = LanguageId::Rust;
        for _ in 0..ALL_LANGUAGES.len() {
            assert_ne!(current.display_name(), "");
            assert_ne!(current.syntax_key(), "");
            current = current.next();
        }
        assert_eq!(current, LanguageId::Rust);
    }
}
