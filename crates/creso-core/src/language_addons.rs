//! Decode and store the language-extension archives used by CresoEdit.

use std::fs::File;
use std::io::{self, Cursor, Read as _};
use std::path::Path;

use serde::Deserialize;
use thiserror::Error;
use zip::ZipArchive;

use crate::{CoreError, LanguageId, atomic_write};

mod dynamic;
pub use dynamic::{BracketStyle, LanguageDefinition, Pack};

const SCHEMA: u32 = 1;
const MAX_ARCHIVE_BYTES: usize = 4 * 1024 * 1024;
const MAX_GRAMMAR_BYTES: usize = 16 * 1024 * 1024;
const MAX_MANIFEST_BYTES: usize = 16 * 1024;
const MAX_QUERY_BYTES: usize = 128 * 1024;

/// Metadata for a downloadable language and its editor grammar keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AddonSpec {
    /// Stable package ID and ZIP basename.
    pub id: &'static str,
    /// Display name and language variants.
    pub name: &'static str,
    /// File types accepted by the package.
    pub file_types: &'static str,
    /// Grammars activated together, including syntax for language variants.
    pub keys: &'static [&'static str],
    /// Language metadata, absent for built-in slots.
    pub definition: Option<&'static LanguageDefinition>,
}

impl AddonSpec {
    const fn new(
        id: &'static str,
        name: &'static str,
        file_types: &'static str,
        keys: &'static [&'static str],
    ) -> Self {
        Self {
            id,
            name,
            file_types,
            keys,
            definition: None,
        }
    }

    /// Finds the package for an editor language. Plain text needs no package.
    pub fn for_language(language: LanguageId) -> Option<&'static Self> {
        if let LanguageId::Pack(pack) = language {
            return Some(pack.spec());
        }
        let key = language.syntax_key();
        ADDONS.iter().find(|package| package.keys.contains(&key))
    }
}

/// Alternate syntax keys used by embedded languages, including Markdown code fences.
pub const fn aliases(key: &str) -> &'static [&'static str] {
    match key.as_bytes() {
        b"bash" => &["sh", "shell", "zsh"],
        b"cpp" => &["c++", "cc", "cxx"],
        b"csharp" => &["c#", "cs", "c_sharp"],
        b"css" => &["pcss", "postcss"],
        b"dockerfile" => &["docker", "containerfile"],
        b"hcl" => &["terraform", "tf", "tfvars"],
        b"html" => &["htm", "svg"],
        b"xml" => &["xlf", "xliff"],
        b"javascript" => &["js", "jsx", "mjs", "cjs"],
        b"json" => &["jsonc"],
        b"kotlin" => &["kt", "kts"],
        b"make" => &["makefile"],
        b"markdown" => &["md", "mdx"],
        b"python" => &["py"],
        b"ruby" => &["rb"],
        b"rust" => &["rs"],
        b"typescript" => &["ts"],
        b"yaml" => &["yml"],
        b"zig" => &["zon"],
        _ => &[],
    }
}

/// Built-in language packages in settings display order.
pub const ADDONS: &[AddonSpec] = &[
    AddonSpec::new("blood", "Blood", ".blood", &["blood"]),
    AddonSpec::new("c", "C", ".c, .h", &["c"]),
    AddonSpec::new("cpp", "C++", ".cpp, .cc, .cxx, .hpp", &["cpp"]),
    AddonSpec::new("csharp", "C#", ".cs, .csx", &["csharp"]),
    AddonSpec::new("cmake", "CMake", "CMakeLists.txt, .cmake", &["cmake"]),
    AddonSpec::new("css", "CSS / PostCSS", ".css, .pcss, .postcss", &["css"]),
    AddonSpec::new(
        "dockerfile",
        "Dockerfile",
        "Dockerfile, Containerfile, .dockerfile",
        &["dockerfile"],
    ),
    AddonSpec::new("fish", "Fish", ".fish", &["fish"]),
    AddonSpec::new("go", "Go", ".go", &["go"]),
    AddonSpec::new("html", "HTML", ".html, .htm, .svg", &["html"]),
    AddonSpec::new("java", "Java", ".java", &["java"]),
    AddonSpec::new(
        "javascript",
        "JavaScript / JSX",
        ".js, .jsx, .mjs, .cjs",
        &["javascript"],
    ),
    AddonSpec::new("json", "JSON / JSONC", ".json, .jsonc", &["json"]),
    AddonSpec::new("kotlin", "Kotlin", ".kt, .kts", &["kotlin"]),
    AddonSpec::new("less", "LESS", ".less", &["less"]),
    AddonSpec::new("lua", "Lua", ".lua", &["lua"]),
    AddonSpec::new(
        "make",
        "Makefile",
        "Makefile, GNUmakefile, .mk, .mak",
        &["make"],
    ),
    AddonSpec::new(
        "markdown",
        "Markdown",
        ".md, .markdown, .mdx",
        &["markdown", "markdown_inline"],
    ),
    AddonSpec::new("php", "PHP", ".php, .phtml", &["php"]),
    AddonSpec::new("python", "Python", ".py, .pyi", &["python"]),
    AddonSpec::new(
        "ruby",
        "Ruby",
        ".rb, Gemfile, Rakefile, .gemspec",
        &["ruby"],
    ),
    AddonSpec::new("rust", "Rust", ".rs", &["rust"]),
    AddonSpec::new("scss", "SCSS", ".scss", &["scss"]),
    AddonSpec::new(
        "bash",
        "Shell",
        ".sh, .bash, .zsh, .bashrc, .zshrc",
        &["bash"],
    ),
    AddonSpec::new("sql", "SQL", ".sql", &["sql"]),
    AddonSpec::new("swift", "Swift", ".swift", &["swift"]),
    AddonSpec::new("hcl", "Terraform / HCL", ".tf, .tfvars, .hcl", &["hcl"]),
    AddonSpec::new("toml", "TOML", ".toml, Cargo.lock", &["toml"]),
    AddonSpec::new(
        "typescript",
        "TypeScript / TSX",
        ".ts, .tsx, .mts, .cts",
        &["typescript", "tsx"],
    ),
    AddonSpec::new("xml", "XML / XLIFF", ".xml, .xlf, .xliff", &["xml"]),
    AddonSpec::new("yaml", "YAML", ".yaml, .yml", &["yaml"]),
    AddonSpec::new("zig", "Zig", ".zig, .zon", &["zig"]),
];

/// A package could not be retrieved, validated, or stored.
#[derive(Debug, Error)]
pub enum AddonError {
    /// A file exceeded the supported size.
    #[error("Language package exceeds the allowed size")]
    TooLarge,
    /// The catalog, checksum, or archive contents were invalid.
    #[error("Invalid language package: {0}")]
    Invalid(&'static str),
    /// A ZIP entry could not be read.
    #[error("Invalid language ZIP: {0}")]
    Zip(#[from] zip::result::ZipError),
    /// The release metadata could not be read.
    #[error("Invalid language metadata: {0}")]
    Metadata(#[from] serde_json::Error),
    /// The grammar query was not UTF-8.
    #[error("Invalid highlighting query: {0}")]
    QueryEncoding(#[from] std::string::FromUtf8Error),
    /// The local installation could not be accessed.
    #[error("Language package I/O: {0}")]
    Io(#[from] io::Error),
    /// The local installation could not be committed.
    #[error("Could not save language package: {0}")]
    Persist(#[from] CoreError),
}

#[derive(Debug, Deserialize)]
struct Manifest {
    schema: u32,
    id: String,
    version: String,
    #[serde(default)]
    language: Option<LanguageDefinition>,
}

/// Validated archive contents. The grammar and query must compile before saving the archive.
#[derive(Debug)]
pub struct LanguageAddon {
    archive: Vec<u8>,
    /// Version shown for the installed language.
    pub version: String,
    /// Tree-sitter resources for the package and its variants.
    pub grammars: Vec<AddonGrammar>,
}

/// One parser and its optional Tree-sitter queries.
#[derive(Debug)]
pub struct AddonGrammar {
    /// Language registry key and WASM module name.
    pub key: &'static str,
    /// Compiled parser binary.
    pub wasm: Vec<u8>,
    /// Syntax color captures.
    pub highlights: String,
    /// Embedded language queries.
    pub injections: String,
    /// Local variable scopes.
    pub locals: String,
    /// Optional definition captures for the project index.
    pub symbols: Option<String>,
}

/// Lightweight grammar metadata loaded at startup without decompressing or compiling WASM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddonGrammarMetadata {
    /// Language registry key and WASM module name.
    pub key: &'static str,
    /// Syntax color captures.
    pub highlights: String,
    /// Embedded language queries.
    pub injections: String,
    /// Local variable scopes.
    pub locals: String,
    /// Optional definition captures for the project index.
    pub symbols: Option<String>,
}

/// Installed language package metadata used to register lazy on-demand WASM parsers at startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageAddonMetadata {
    /// Version shown for the installed language.
    pub version: String,
    /// Query metadata for the package and its variants.
    pub grammars: Vec<AddonGrammarMetadata>,
}

impl LanguageAddon {
    /// Parses a downloaded archive and checks it against the trusted release version.
    ///
    /// # Errors
    /// Returns an error for invalid resources, a mismatched version or an oversized ZIP.
    pub fn from_release(
        spec: &AddonSpec,
        archive: Vec<u8>,
        version: &str,
    ) -> Result<Self, AddonError> {
        if archive.len() > MAX_ARCHIVE_BYTES {
            return Err(AddonError::Invalid("the archive is too large"));
        }
        let addon = Self::parse(spec, archive)?;
        if addon.version != version {
            return Err(AddonError::Invalid(
                "the version does not match the catalog",
            ));
        }
        Ok(addon)
    }

    /// Loads an installed language package using only local storage. Run on a background thread.
    ///
    /// # Errors
    /// Returns an error if the file exists but cannot be read or validated.
    pub fn load(spec: &AddonSpec, directory: &Path) -> Result<Option<Self>, AddonError> {
        let file = match File::open(directory.join(format!("{}.zip", spec.id))) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        Self::parse(spec, read_limited(file, MAX_ARCHIVE_BYTES)?).map(Some)
    }

    /// Loads only the manifest and Tree-sitter query files of an installed language package,
    /// deferring `.wasm` extraction and JIT compilation until a file of that language is opened.
    ///
    /// # Errors
    /// Returns an error if the archive exists but its manifest, grammar entry, or queries are invalid.
    pub fn load_metadata(
        spec: &AddonSpec,
        directory: &Path,
    ) -> Result<Option<LanguageAddonMetadata>, AddonError> {
        let file = match File::open(directory.join(format!("{}.zip", spec.id))) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        let file_len = file.metadata()?.len();
        if file_len > MAX_ARCHIVE_BYTES as u64 {
            return Err(AddonError::TooLarge);
        }
        let mut zip = ZipArchive::new(file)?;
        let manifest = read_validated_manifest(&mut zip, spec)?;
        let grammars = spec
            .keys
            .iter()
            .map(|&key| read_grammar_metadata(&mut zip, key, spec))
            .collect::<Result<_, _>>()?;
        Ok(Some(LanguageAddonMetadata {
            version: manifest.version,
            grammars,
        }))
    }

    /// Extracts only the compiled `.wasm` binary for `key` from an installed language archive.
    ///
    /// # Errors
    /// Returns an error if the archive or grammar entry is missing, oversized, or not valid WASM.
    pub fn load_grammar_wasm(
        spec: &AddonSpec,
        key: &'static str,
        directory: &Path,
    ) -> Result<Vec<u8>, AddonError> {
        if !spec.keys.contains(&key) {
            return Err(AddonError::Invalid("unknown grammar key for language pack"));
        }
        let file = File::open(directory.join(format!("{}.zip", spec.id)))?;
        let file_len = file.metadata()?.len();
        if file_len > MAX_ARCHIVE_BYTES as u64 {
            return Err(AddonError::TooLarge);
        }
        let mut zip = ZipArchive::new(file)?;
        let _manifest = read_validated_manifest(&mut zip, spec)?;
        let (binary, _) = grammar_entry_names(key);
        let wasm = read_limited(zip.by_name(&binary)?, MAX_GRAMMAR_BYTES)?;
        if !wasm.starts_with(b"\0asm") {
            return Err(AddonError::Invalid("the grammar is not WebAssembly"));
        }
        Ok(wasm)
    }

    /// Saves a verified package atomically after the caller has compiled its grammar.
    ///
    /// # Errors
    /// Returns an error if the add-on directory or archive could not be written.
    pub fn save(&self, spec: &AddonSpec, directory: &Path) -> Result<(), AddonError> {
        std::fs::create_dir_all(directory)?;
        atomic_write(&directory.join(format!("{}.zip", spec.id)), &self.archive)?;
        Ok(())
    }

    /// Removes a language package from local storage. Run on a background thread.
    ///
    /// # Errors
    /// Returns an error if an existing archive could not be removed.
    pub fn remove(spec: &AddonSpec, directory: &Path) -> Result<(), AddonError> {
        match std::fs::remove_file(directory.join(format!("{}.zip", spec.id))) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err.into()),
        }
    }

    fn parse(spec: &AddonSpec, archive: Vec<u8>) -> Result<Self, AddonError> {
        let mut zip = ZipArchive::new(Cursor::new(&archive))?;
        let manifest = read_validated_manifest(&mut zip, spec)?;
        let grammars = spec
            .keys
            .iter()
            .map(|&key| read_grammar(&mut zip, key, spec))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            archive,
            version: manifest.version,
            grammars,
        })
    }
}

fn read_validated_manifest<R: io::Read + io::Seek>(
    zip: &mut ZipArchive<R>,
    spec: &AddonSpec,
) -> Result<Manifest, AddonError> {
    let manifest = read_manifest(zip, spec.id)?;
    if spec.definition.is_some()
        && Pack::describe(spec.id, manifest.language.as_ref())?.spec() != spec
    {
        return Err(AddonError::Invalid(
            "language definition differs from the catalog",
        ));
    }
    Ok(manifest)
}

fn read_manifest<R: io::Read + io::Seek>(
    zip: &mut ZipArchive<R>,
    id: &str,
) -> Result<Manifest, AddonError> {
    let manifest = read_limited(zip.by_name("manifest.json")?, MAX_MANIFEST_BYTES)?;
    let manifest: Manifest = serde_json::from_slice(&manifest)?;
    if manifest.schema != SCHEMA || manifest.id != id || manifest.version.trim().is_empty() {
        return Err(AddonError::Invalid("the manifest is unsupported"));
    }
    Ok(manifest)
}

fn grammar_entry_names(key: &'static str) -> (String, String) {
    // Keep the Go pilot archive readable after upgrading CresoEdit.
    if key == "go" {
        ("grammar.wasm".to_owned(), String::new())
    } else {
        (format!("{key}.wasm"), format!("{key}."))
    }
}

fn read_queries<R: io::Read + io::Seek>(
    zip: &mut ZipArchive<R>,
    query_prefix: &str,
) -> Result<(String, String, String), AddonError> {
    let mut query =
        |kind: &str, required: bool| match zip.by_name(&format!("{query_prefix}{kind}.scm")) {
            Ok(file) => Ok(String::from_utf8(read_limited(file, MAX_QUERY_BYTES)?)?),
            Err(zip::result::ZipError::FileNotFound) if !required => Ok(String::new()),
            Err(err) => Err(AddonError::from(err)),
        };
    Ok((
        query("highlights", true)?,
        query("injections", false)?,
        query("locals", false)?,
    ))
}

fn read_grammar_metadata<R: io::Read + io::Seek>(
    zip: &mut ZipArchive<R>,
    key: &'static str,
    spec: &AddonSpec,
) -> Result<AddonGrammarMetadata, AddonError> {
    let (binary, query_prefix) = grammar_entry_names(key);
    {
        let entry = zip.by_name(&binary)?;
        if entry.size() > MAX_GRAMMAR_BYTES as u64 {
            return Err(AddonError::TooLarge);
        }
        if entry.size() < 4 {
            return Err(AddonError::Invalid("the grammar is not WebAssembly"));
        }
    }
    let (highlights, injections, locals) = read_queries(zip, &query_prefix)?;
    Ok(AddonGrammarMetadata {
        symbols: read_symbols(zip, spec)?,
        key,
        highlights,
        injections,
        locals,
    })
}

fn read_grammar<R: io::Read + io::Seek>(
    zip: &mut ZipArchive<R>,
    key: &'static str,
    spec: &AddonSpec,
) -> Result<AddonGrammar, AddonError> {
    let (binary, query_prefix) = grammar_entry_names(key);
    let wasm = read_limited(zip.by_name(&binary)?, MAX_GRAMMAR_BYTES)?;
    if !wasm.starts_with(b"\0asm") {
        return Err(AddonError::Invalid("the grammar is not WebAssembly"));
    }
    let (highlights, injections, locals) = read_queries(zip, &query_prefix)?;
    Ok(AddonGrammar {
        symbols: read_symbols(zip, spec)?,
        key,
        wasm,
        highlights,
        injections,
        locals,
    })
}

fn read_symbols<R: io::Read + io::Seek>(
    zip: &mut ZipArchive<R>,
    spec: &AddonSpec,
) -> Result<Option<String>, AddonError> {
    if !spec.definition.is_some_and(|definition| definition.symbols) {
        return Ok(None);
    }
    let file = zip.by_name(&format!("{}.tags.scm", spec.id))?;
    Ok(Some(String::from_utf8(read_limited(
        file,
        MAX_QUERY_BYTES,
    )?)?))
}

fn read_limited(reader: impl io::Read, max: usize) -> Result<Vec<u8>, AddonError> {
    let mut bytes = Vec::new();
    reader.take((max + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(AddonError::TooLarge);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write as _};

    use super::{AddonError, AddonSpec, LanguageAddon};
    use crate::{ALL_LANGUAGES, LanguageId};
    use zip::{ZipWriter, write::SimpleFileOptions};

    #[test]
    fn local_install_round_trips_and_rejects_the_wrong_language() -> Result<(), AddonError> {
        let fixture = |id| -> Result<Vec<u8>, AddonError> {
            let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
            let options = SimpleFileOptions::default();
            archive.start_file("manifest.json", options)?;
            write!(
                archive,
                r#"{{"schema":1,"id":"{id}","version":"1.0.0","extensions":["go"]}}"#
            )?;
            archive.start_file("grammar.wasm", options)?;
            archive.write_all(b"\0asm\x01\0\0\0")?;
            archive.start_file("highlights.scm", options)?;
            archive.write_all(b"(identifier) @variable")?;
            Ok(archive.finish()?.into_inner())
        };
        let directory = tempfile::tempdir()?;
        let spec = AddonSpec::for_language(LanguageId::Go)
            .ok_or(AddonError::Invalid("missing Go entry"))?;
        assert!(LanguageAddon::load(spec, directory.path())?.is_none());
        let addon = LanguageAddon::from_release(spec, fixture("go")?, "1.0.0")?;
        assert!(LanguageAddon::from_release(spec, fixture("go")?, "2.0.0").is_err());
        addon.save(spec, directory.path())?;
        assert_eq!(
            LanguageAddon::load(spec, directory.path())?
                .map(|addon| addon.version)
                .as_deref(),
            Some("1.0.0")
        );
        let metadata = LanguageAddon::load_metadata(spec, directory.path())?
            .ok_or(AddonError::Invalid("missing metadata"))?;
        assert_eq!(metadata.version, "1.0.0");
        assert_eq!(metadata.grammars.len(), 1);
        assert_eq!(
            metadata.grammars.first().map(|g| g.highlights.as_str()),
            Some("(identifier) @variable")
        );
        assert_eq!(
            LanguageAddon::load_grammar_wasm(spec, "go", directory.path())?,
            b"\0asm\x01\0\0\0"
        );
        assert!(LanguageAddon::load_grammar_wasm(spec, "rust", directory.path()).is_err());
        assert!(matches!(
            LanguageAddon::parse(spec, fixture("rust")?),
            Err(AddonError::Invalid(_))
        ));
        LanguageAddon::remove(spec, directory.path())?;
        assert!(LanguageAddon::load(spec, directory.path())?.is_none());
        assert!(LanguageAddon::load_metadata(spec, directory.path())?.is_none());
        LanguageAddon::remove(spec, directory.path())?;
        Ok(())
    }

    #[test]
    fn stylesheet_dialects_use_their_own_packages() {
        let id = |language| AddonSpec::for_language(language).map(|spec| spec.id);
        assert_eq!(id(LanguageId::Css), Some("css"));
        assert_eq!(id(LanguageId::Less), Some("less"));
        assert_eq!(id(LanguageId::Scss), Some("scss"));
    }

    #[test]
    fn all_code_languages_have_a_package() {
        for &language in ALL_LANGUAGES {
            assert_eq!(
                AddonSpec::for_language(language).is_some(),
                language != LanguageId::PlainText
            );
        }
    }
}
