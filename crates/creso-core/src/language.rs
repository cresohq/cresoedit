//! Language identification and Tree-sitter syntax key mapping.

use std::path::Path;

use crate::language_addons::Pack;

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
    /// Shell scripts (`.sh`, `.bash`, `.zsh`) and Bash and Zsh startup files.
    Shell,
    /// Fish shell scripts (`.fish`), whose `function … end` blocks are not valid Bash.
    Fish,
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
    /// CSS, also for `PostCSS` files (`.css`, `.pcss`, `.postcss`).
    Css,
    /// LESS (`.less`).
    Less,
    /// SCSS (`.scss`).
    Scss,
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
    /// Blood (`.blood`).
    Blood,
    /// Dockerfiles and Containerfiles.
    Dockerfile,
    /// Terraform and HCL (`.tf`, `.tfvars`, `.hcl`).
    Hcl,
    /// Makefiles and Make include files.
    Make,
    /// `CMake` scripts and `CMakeLists.txt`.
    Cmake,
    /// A language supplied by an installed grammar archive.
    Pack(&'static Pack),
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
    LanguageId::Fish,
    LanguageId::Sql,
    LanguageId::Json,
    LanguageId::Toml,
    LanguageId::Yaml,
    LanguageId::Markdown,
    LanguageId::Html,
    LanguageId::Xml,
    LanguageId::Xliff,
    LanguageId::Css,
    LanguageId::Less,
    LanguageId::Scss,
    LanguageId::C,
    LanguageId::Cpp,
    LanguageId::CSharp,
    LanguageId::Java,
    LanguageId::Kotlin,
    LanguageId::Swift,
    LanguageId::Ruby,
    LanguageId::Lua,
    LanguageId::Zig,
    LanguageId::Blood,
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
                ".bashrc" | ".bash_profile" | ".bash_login" | ".bash_logout" | ".zshrc"
                | ".zshenv" | ".zprofile" | ".zlogin" | ".zlogout" => return Self::Shell,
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
            "sh" | "bash" | "zsh" | "zsh-theme" => Self::Shell,
            "fish" => Self::Fish,
            "sql" => Self::Sql,
            "json" | "jsonc" => Self::Json,
            "toml" => Self::Toml,
            "yml" | "yaml" => Self::Yaml,
            "md" | "markdown" | "mdx" => Self::Markdown,
            // SVG is XML markup; HTML is the closest available grammar.
            "html" | "htm" | "svg" => Self::Html,
            "xml" => Self::Xml,
            "xlf" | "xliff" => Self::Xliff,
            "css" | "pcss" | "postcss" => Self::Css,
            "less" => Self::Less,
            "scss" => Self::Scss,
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
            "blood" => Self::Blood,
            "dockerfile" | "containerfile" => Self::Dockerfile,
            "tf" | "tfvars" | "hcl" => Self::Hcl,
            "mk" | "mak" => Self::Make,
            "cmake" => Self::Cmake,
            other => Pack::for_extension(other).unwrap_or_default(),
        }
    }

    /// Maps a VS Code language identifier (as used in snippet `scope` fields and
    /// snippet file names) to a [`LanguageId`]. Matching ignores ASCII case and
    /// surrounding whitespace; unknown identifiers return `None`.
    pub fn from_vscode_id(id: &str) -> Option<Self> {
        let id = id.trim().to_ascii_lowercase();
        Self::builtin_vscode_id(&id).or_else(|| Pack::installed(&id).map(Self::Pack))
    }

    pub(crate) fn builtin_vscode_id(id: &str) -> Option<Self> {
        let language = match id {
            "rust" => Self::Rust,
            "typescript" => Self::TypeScript,
            "typescriptreact" => Self::Tsx,
            "javascript" => Self::JavaScript,
            "javascriptreact" => Self::Jsx,
            "php" => Self::Php,
            "python" => Self::Python,
            "go" => Self::Go,
            "shellscript" | "shell" | "sh" | "bash" | "zsh" => Self::Shell,
            "fish" => Self::Fish,
            "sql" => Self::Sql,
            "json" | "jsonc" => Self::Json,
            "toml" => Self::Toml,
            "yaml" => Self::Yaml,
            "markdown" | "mdx" => Self::Markdown,
            "html" => Self::Html,
            "xml" => Self::Xml,
            "xliff" => Self::Xliff,
            "css" | "postcss" => Self::Css,
            "less" => Self::Less,
            "scss" => Self::Scss,
            "c" => Self::C,
            "cpp" => Self::Cpp,
            "csharp" => Self::CSharp,
            "java" => Self::Java,
            "kotlin" => Self::Kotlin,
            "swift" => Self::Swift,
            "ruby" => Self::Ruby,
            "lua" => Self::Lua,
            "zig" => Self::Zig,
            "blood" => Self::Blood,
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
            Self::Fish => "Fish",
            Self::Sql => "SQL",
            Self::Json => "JSON",
            Self::Toml => "TOML",
            Self::Yaml => "YAML",
            Self::Markdown => "Markdown",
            Self::Html => "HTML",
            Self::Xml => "XML",
            Self::Xliff => "XLIFF",
            Self::Css => "CSS",
            Self::Less => "LESS",
            Self::Scss => "SCSS",
            Self::C => "C",
            Self::Cpp => "C++",
            Self::CSharp => "C#",
            Self::Java => "Java",
            Self::Kotlin => "Kotlin",
            Self::Swift => "Swift",
            Self::Ruby => "Ruby",
            Self::Lua => "Lua",
            Self::Zig => "Zig",
            Self::Blood => "Blood",
            Self::Pack(pack) => pack.spec().name,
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
            Self::Fish => "fish",
            Self::Sql => "sql",
            Self::Json => "json",
            Self::Toml => "toml",
            Self::Yaml => "yaml",
            Self::Markdown => "markdown",
            Self::Html => "html",
            Self::Xml | Self::Xliff => "xml",
            Self::Css => "css",
            Self::Less => "less",
            Self::Scss => "scss",
            Self::C => "c",
            Self::Cpp => "cpp",
            Self::CSharp => "csharp",
            Self::Java => "java",
            Self::Kotlin => "kotlin",
            Self::Swift => "swift",
            Self::Ruby => "ruby",
            Self::Lua => "lua",
            Self::Zig => "zig",
            Self::Blood => "blood",
            Self::Pack(pack) => pack.spec().id,
            Self::Dockerfile => "dockerfile",
            Self::Hcl => "hcl",
            Self::Make => "make",
            Self::Cmake => "cmake",
            Self::PlainText => "text",
        }
    }

    /// Cycles through built-ins and installed packs, with plain text last.
    #[must_use]
    pub fn next(self) -> Self {
        if let Self::Pack(current) = self {
            return Pack::all()
                .into_iter()
                .find(|pack| pack.spec().id > current.spec().id)
                .map_or(Self::PlainText, Self::Pack);
        }
        let mut cycle = ALL_LANGUAGES
            .iter()
            .copied()
            .chain(ALL_LANGUAGES.first().copied());
        let _ = cycle.find(|&language| language == self);
        match cycle.next() {
            Some(Self::PlainText) => Pack::all()
                .first()
                .map_or(Self::PlainText, |pack| Self::Pack(pack)),
            other => other.unwrap_or_default(),
        }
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
mod tests;
