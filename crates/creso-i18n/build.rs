//! Turns `locales/<language>/<area>.toml` into constant tables. English defines the keys; the
//! build fails when another language has a key or placeholder English lacks.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use std::{env, fs, io};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const ENGLISH: &str = "en";
const LANGUAGE_FILE: &str = "language";
const FORMS: [&str; 4] = ["one", "few", "many", "other"];

#[derive(Clone)]
enum Text {
    Plain(String),
    /// The forms in the order of [`FORMS`]; a missing one uses `other`.
    Plural([String; 4]),
}

struct Language {
    code: String,
    name: String,
    plural: String,
    component_locale: String,
    system_locales: Vec<String>,
    texts: BTreeMap<String, Text>,
}

fn main() -> Result<()> {
    let mut cargo = io::stdout();
    writeln!(cargo, "cargo::rerun-if-changed=locales")?;
    writeln!(cargo, "cargo::rerun-if-changed=build.rs")?;
    let mut codes = Vec::new();
    for entry in fs::read_dir("locales")? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            codes.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    codes.sort_by_key(|code| (code != ENGLISH, code.clone()));
    let languages = codes
        .iter()
        .map(|code| read_language(code))
        .collect::<Result<Vec<_>>>()?;
    let english = languages.first().ok_or("locales/en is missing")?;
    for language in &languages {
        check(language, english)?;
    }

    let mut out = String::new();
    write_keys(&mut out, english)?;
    writeln!(out, "pub(crate) const LANGUAGES: &[LanguageData] = &[")?;
    for language in &languages {
        write_language(&mut out, language, english, "")?;
    }
    let pseudo = Language {
        code: "en-XA".into(),
        name: "Pseudo (untranslated texts stand out)".into(),
        plural: english.plural.clone(),
        component_locale: english.component_locale.clone(),
        system_locales: Vec::new(),
        texts: english
            .texts
            .iter()
            .map(|(key, text)| (key.clone(), pseudo_text(text)))
            .collect(),
    };
    write_language(&mut out, &pseudo, english, "#[cfg(debug_assertions)]\n")?;
    writeln!(out, "];")?;
    fs::write(Path::new(&env::var("OUT_DIR")?).join("texts.rs"), out)?;
    Ok(())
}

fn read_language(code: &str) -> Result<Language> {
    let folder = Path::new("locales").join(code);
    let mut texts = BTreeMap::new();
    let mut meta = toml::Table::new();
    for entry in fs::read_dir(&folder)? {
        let path = entry?.path();
        if path.extension().is_none_or(|extension| extension != "toml") {
            continue;
        }
        let area = path.file_stem().unwrap_or_default().to_string_lossy();
        let table: toml::Table = fs::read_to_string(&path)?
            .parse()
            .map_err(|err| format!("{}: {err}", path.display()))?;
        if area == LANGUAGE_FILE {
            meta = table;
        } else {
            collect(&area, &table, &mut texts)?;
        }
    }
    let field = |name: &str| -> Result<String> {
        Ok(meta
            .get(name)
            .and_then(toml::Value::as_str)
            .ok_or_else(|| format!("locales/{code}/language.toml needs `{name}`"))?
            .to_owned())
    };
    let system_locales = meta
        .get("system_locales")
        .and_then(toml::Value::as_array)
        .and_then(|locales| {
            let names = locales.iter().map(|name| name.as_str().map(str::to_owned));
            names.collect::<Option<Vec<_>>>()
        })
        .ok_or_else(|| format!("locales/{code}/language.toml needs a list `system_locales`"))?;
    Ok(Language {
        code: code.to_owned(),
        name: field("name")?,
        plural: field("plural")?,
        component_locale: field("component_locale")?,
        system_locales,
        texts,
    })
}

fn collect(prefix: &str, table: &toml::Table, texts: &mut BTreeMap<String, Text>) -> Result<()> {
    for (name, value) in table {
        let key = format!("{prefix}.{name}");
        match value {
            toml::Value::String(text) => {
                texts.insert(key, Text::Plain(text.clone()));
            }
            toml::Value::Table(forms) if forms.get("other").is_some_and(toml::Value::is_str) => {
                let other = forms.get("other").and_then(toml::Value::as_str);
                if let Some(form) = forms.keys().find(|form| !FORMS.contains(&form.as_str())) {
                    return Err(format!("{key}: unknown plural form `{form}`").into());
                }
                let text = FORMS.map(|form| {
                    let text = forms.get(form).and_then(toml::Value::as_str).or(other);
                    text.unwrap_or_default().to_owned()
                });
                texts.insert(key, Text::Plural(text));
            }
            toml::Value::Table(nested) => collect(&key, nested, texts)?,
            _ => return Err(format!("{key}: expected a text").into()),
        }
    }
    Ok(())
}

/// The names in `{name}` placeholders.
fn placeholders(text: &Text) -> BTreeSet<String> {
    let forms = match text {
        Text::Plain(text) => std::slice::from_ref(text),
        Text::Plural(forms) => forms.as_slice(),
    };
    let mut names = BTreeSet::new();
    for form in forms {
        let mut rest = form.as_str();
        while let Some((_, after)) = rest.split_once('{') {
            rest = after;
            if let Some((name, _)) = after.split_once('}')
                && !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_:-".contains(c))
            {
                names.insert(name.to_owned());
            }
        }
    }
    names
}

fn check(language: &Language, english: &Language) -> Result<()> {
    let code = &language.code;
    for (key, text) in &language.texts {
        let Some(original) = english.texts.get(key) else {
            return Err(format!("locales/{code}: `{key}` does not exist in English").into());
        };
        if matches!(text, Text::Plural(_)) != matches!(original, Text::Plural(_)) {
            return Err(
                format!("locales/{code}: `{key}` must have plural forms like English").into(),
            );
        }
        let (found, expected) = (placeholders(text), placeholders(original));
        if found != expected {
            return Err(format!(
                "locales/{code}: `{key}` has the placeholders {found:?}, English has {expected:?}"
            )
            .into());
        }
    }
    Ok(())
}

fn write_keys(out: &mut String, english: &Language) -> Result<()> {
    writeln!(out, "pub(crate) const KEYS: &[KeyData] = &[")?;
    for (key, text) in &english.texts {
        let names = placeholders(text);
        let plural = matches!(text, Text::Plural(_));
        writeln!(
            out,
            "KeyData {{ name: {key:?}, placeholders: &{names:?}, plural: {plural} }},",
            names = names.iter().collect::<Vec<_>>()
        )?;
    }
    writeln!(out, "];")?;
    Ok(())
}

fn write_language(
    out: &mut String,
    language: &Language,
    english: &Language,
    cfg: &str,
) -> Result<()> {
    writeln!(
        out,
        "{cfg}LanguageData {{ code: {:?}, name: {:?}, plural: PluralRule::named({:?}), component_locale: {:?}, system_locales: &{:?}, texts: &[",
        language.code,
        language.name,
        language.plural,
        language.component_locale,
        language.system_locales
    )?;
    for (key, original) in &english.texts {
        match language.texts.get(key).unwrap_or(original) {
            Text::Plain(text) => writeln!(out, "Text::Plain({text:?}),")?,
            Text::Plural(forms) => writeln!(out, "Text::Plural(&{forms:?}),")?,
        }
    }
    writeln!(out, "] }},")?;
    Ok(())
}

fn pseudo_text(text: &Text) -> Text {
    match text {
        Text::Plain(text) => Text::Plain(pseudo(text)),
        Text::Plural(forms) => Text::Plural(forms.clone().map(|form| pseudo(&form))),
    }
}

/// Accents the letters outside placeholders, so a text that skips the language files stands out.
fn pseudo(text: &str) -> String {
    let mut in_placeholder = false;
    let accented: String = text
        .chars()
        .map(|c| {
            match c {
                '{' => in_placeholder = true,
                '}' => in_placeholder = false,
                _ => {}
            }
            match c {
                _ if in_placeholder => c,
                'a' => 'á',
                'e' => 'é',
                'i' => 'í',
                'o' => 'ó',
                'u' => 'ú',
                'A' => 'Á',
                'E' => 'É',
                'I' => 'Í',
                'O' => 'Ó',
                'U' => 'Ú',
                _ => c,
            }
        })
        .collect();
    format!("[{accented}]")
}
