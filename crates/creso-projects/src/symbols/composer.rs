//! Composer PSR-4 and classmap autoloading (`composer.json` + `vendor/composer/autoload_*.php`).
//!
//! Enables instant Go-to-Definition into `vendor/` packages (e.g. `Psr\Http\Message\ServerRequestInterface`,
//! TYPO3, Symfony, Laravel) without indexing `vendor/` into memory.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Parsed Composer autoload tables for a PHP project.
#[derive(Debug, Default, Clone)]
pub(crate) struct ComposerAutoload {
    /// PSR-4 namespace prefix (trailing `\`) → candidate base directories, longest prefix first.
    psr4_prefixes: Vec<(String, PathBuf)>,
    /// Lowercase FQN → exact PHP file path from `vendor/composer/autoload_classmap.php`.
    classmap: HashMap<String, PathBuf>,
}

impl ComposerAutoload {
    /// Loads `composer.json` and generated `vendor/composer/autoload_{psr4,classmap}.php` under `root`.
    pub(crate) fn load(root: &Path) -> Self {
        let mut psr4_prefixes = Vec::new();
        let mut vendor_dir = root.join("vendor");

        if let Ok(raw) = fs::read_to_string(root.join("composer.json"))
            && let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw)
        {
            if let Some(custom_vendor) = json
                .get("config")
                .and_then(|c| c.get("vendor-dir"))
                .and_then(serde_json::Value::as_str)
                && !custom_vendor.is_empty()
            {
                vendor_dir = root.join(custom_vendor);
            }
            collect_composer_json_psr4(root, &json, &mut psr4_prefixes);
        }

        let composer_dir = vendor_dir.join("composer");
        if let Ok(raw) = fs::read_to_string(composer_dir.join("autoload_psr4.php")) {
            parse_autoload_psr4_php(&raw, &vendor_dir, root, &mut psr4_prefixes);
        }

        let mut classmap = HashMap::new();
        if let Ok(raw) = fs::read_to_string(composer_dir.join("autoload_classmap.php")) {
            parse_autoload_classmap_php(&raw, &vendor_dir, root, &mut classmap);
        }

        // Longest prefix first so more specific namespaces match before shorter parents.
        psr4_prefixes.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
        psr4_prefixes.dedup();

        Self {
            psr4_prefixes,
            classmap,
        }
    }

    /// Resolves a PHP fully-qualified class/interface/trait/enum name to its file on disk.
    pub(crate) fn resolve_class_path(&self, fqn: &str) -> Option<PathBuf> {
        let clean = fqn.trim_start_matches('\\');
        if let Some(exact) = self.classmap.get(&clean.to_ascii_lowercase())
            && exact.is_file()
        {
            return Some(exact.clone());
        }

        for (prefix, base_dir) in &self.psr4_prefixes {
            if let Some(rest) = strip_prefix_ignore_ascii_case(clean, prefix) {
                let rel_file = format!("{}.php", rest.replace('\\', "/"));
                let candidate = base_dir.join(rel_file);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        None
    }
}

fn collect_composer_json_psr4(
    root: &Path,
    json: &serde_json::Value,
    out: &mut Vec<(String, PathBuf)>,
) {
    for section in ["autoload", "autoload-dev"] {
        let Some(psr4) = json
            .get(section)
            .and_then(|s| s.get("psr-4"))
            .and_then(serde_json::Value::as_object)
        else {
            continue;
        };
        for (prefix, target) in psr4 {
            let normalized = normalize_ns_prefix(prefix);
            match target {
                serde_json::Value::String(dir) => out.push((normalized, root.join(dir))),
                serde_json::Value::Array(dirs) => {
                    for dir in dirs.iter().filter_map(serde_json::Value::as_str) {
                        out.push((normalized.clone(), root.join(dir)));
                    }
                }
                _ => {}
            }
        }
    }
}

/// Parses Composer's generated `vendor/composer/autoload_psr4.php`.
///
/// Example lines:
/// `'Psr\\Http\\Message\\' => array($vendorDir . '/psr/http-message/src'),`
/// `'App\\' => array($baseDir . '/src', $baseDir . '/lib'),`
fn parse_autoload_psr4_php(
    source: &str,
    vendor_dir: &Path,
    base_dir: &Path,
    out: &mut Vec<(String, PathBuf)>,
) {
    for line in source.lines() {
        let Some((lhs, rhs)) = line.split_once("=>") else {
            continue;
        };
        let Some(raw_prefix) = extract_php_single_quoted(lhs.trim()) else {
            continue;
        };
        let prefix = normalize_ns_prefix(&unescape_php_string(raw_prefix));
        for part in rhs.split(',') {
            if let Some(path) = parse_composer_path_expr(part, vendor_dir, base_dir) {
                out.push((prefix.clone(), path));
            }
        }
    }
}

/// Parses Composer's generated `vendor/composer/autoload_classmap.php`.
///
/// Example line:
/// `'Psr\\Http\\Message\\ServerRequestInterface' => $vendorDir . '/psr/http-message/src/ServerRequestInterface.php',`
fn parse_autoload_classmap_php(
    source: &str,
    vendor_dir: &Path,
    base_dir: &Path,
    out: &mut HashMap<String, PathBuf>,
) {
    for line in source.lines() {
        let Some((lhs, rhs)) = line.split_once("=>") else {
            continue;
        };
        let Some(raw_fqn) = extract_php_single_quoted(lhs.trim()) else {
            continue;
        };
        let fqn = unescape_php_string(raw_fqn);
        if fqn.is_empty() {
            continue;
        }
        if let Some(path) = parse_composer_path_expr(rhs, vendor_dir, base_dir) {
            out.insert(fqn.to_ascii_lowercase(), path);
        }
    }
}

fn parse_composer_path_expr(expr: &str, vendor_dir: &Path, base_dir: &Path) -> Option<PathBuf> {
    let trimmed = expr
        .trim()
        .trim_start_matches("array(")
        .trim_start_matches('[')
        .trim_end_matches([',', ')', ']', ';'])
        .trim();

    if let Some(rest) = trimmed.strip_prefix("$vendorDir") {
        let suffix = extract_php_single_quoted(rest.trim().strip_prefix('.')?.trim())?;
        return Some(join_composer_suffix(
            vendor_dir,
            &unescape_php_string(suffix),
        ));
    }
    if let Some(rest) = trimmed.strip_prefix("$baseDir") {
        let suffix = extract_php_single_quoted(rest.trim().strip_prefix('.')?.trim())?;
        return Some(join_composer_suffix(base_dir, &unescape_php_string(suffix)));
    }
    if let Some(literal) = extract_php_single_quoted(trimmed) {
        let unescaped = unescape_php_string(literal);
        let path = PathBuf::from(&unescaped);
        return if path.is_absolute() {
            Some(path)
        } else {
            Some(base_dir.join(path))
        };
    }
    None
}

fn join_composer_suffix(base: &Path, suffix: &str) -> PathBuf {
    let clean = suffix.trim_start_matches('/');
    if clean.is_empty() {
        base.to_path_buf()
    } else {
        base.join(clean)
    }
}

fn extract_php_single_quoted(s: &str) -> Option<&str> {
    let start = s.find('\'')?;
    let rest = s.get(start + 1..)?;
    let mut escaped = false;
    for (idx, ch) in rest.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
        } else if ch == '\'' {
            return rest.get(..idx);
        }
    }
    None
}

fn unescape_php_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(next) = chars.next() {
                match next {
                    '\\' => out.push('\\'),
                    '\'' => out.push('\''),
                    other => {
                        out.push('\\');
                        out.push(other);
                    }
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn normalize_ns_prefix(prefix: &str) -> String {
    let clean = prefix.trim_start_matches('\\');
    if clean.ends_with('\\') || clean.is_empty() {
        clean.to_owned()
    } else {
        format!("{clean}\\")
    }
}

fn strip_prefix_ignore_ascii_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    if text.len() < prefix.len() {
        return None;
    }
    let head = text.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        text.get(prefix.len()..)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use tempfile::tempdir;

    use super::ComposerAutoload;

    #[test]
    fn resolves_psr4_and_classmap_entries_from_vendor_composer() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let psr_file = dir
            .path()
            .join("vendor/psr/http-message/src/ServerRequestInterface.php");
        let legacy_file = dir.path().join("vendor/acme/legacy/LegacyHelper.php");
        let composer_dir = dir.path().join("vendor/composer");
        fs::create_dir_all(psr_file.parent().ok_or("missing parent")?)?;
        fs::create_dir_all(legacy_file.parent().ok_or("missing parent")?)?;
        fs::create_dir_all(&composer_dir)?;

        fs::write(
            &psr_file,
            "<?php\nnamespace Psr\\Http\\Message;\ninterface ServerRequestInterface {}\n",
        )?;
        fs::write(&legacy_file, "<?php\nclass LegacyHelper {}\n")?;
        fs::write(
            composer_dir.join("autoload_psr4.php"),
            "<?php\n$vendorDir = dirname(__DIR__);\n$baseDir = dirname($vendorDir);\nreturn array(\n    'Psr\\\\Http\\\\Message\\\\' => array($vendorDir . '/psr/http-message/src'),\n);\n",
        )?;
        fs::write(
            composer_dir.join("autoload_classmap.php"),
            "<?php\n$vendorDir = dirname(__DIR__);\nreturn array(\n    'Acme\\\\Legacy\\\\LegacyHelper' => $vendorDir . '/acme/legacy/LegacyHelper.php',\n);\n",
        )?;

        let autoload = ComposerAutoload::load(dir.path());
        assert_eq!(
            autoload.resolve_class_path("Psr\\Http\\Message\\ServerRequestInterface"),
            Some(psr_file)
        );
        assert_eq!(
            autoload.resolve_class_path("Acme\\Legacy\\LegacyHelper"),
            Some(legacy_file)
        );
        Ok(())
    }
}
