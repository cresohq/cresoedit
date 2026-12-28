# Interface texts and translations

Every text CresoEdit shows lives in `crates/creso-i18n/locales/`, one folder per language and one
TOML file per area of the app (`git.toml`, `settings.toml`, …). English (`en`) is the source: it
defines the keys, and a language that lacks a key shows the English text. The files are compiled
into the app, so a lookup costs one array access and nothing is read at startup.

Simplified Chinese (`zh-CN`) ships as a beta: agents translated it and no native speaker has
checked every text yet. Its terms and style are in
[GLOSSARY.md](../crates/creso-i18n/locales/zh-CN/GLOSSARY.md). To correct a text, edit its line in
`locales/zh-CN/` and open a pull request; no Rust is needed.

## Add a language

1. Copy `locales/en` to `locales/<code>`, for example `locales/zh-CN`.
2. Fill in `language.toml`:

   | Key | Meaning |
   |---|---|
   | `name` | The language's name in the language itself, as Settings shows it. |
   | `plural` | The plural rule: `other` (one form, such as Chinese and Japanese), `one_other` (English, German), `zero_one_other` (French), `east_slavic` (Russian, Ukrainian), or `polish`. A language that needs another rule adds it in `src/plural.rs`. |
   | `component_locale` | The locale of the UI component library for its own texts, such as `zh-CN`. It knows only `en` and `zh-CN`: add your language to every text in `kit/creso-kit-component/locales/ui.yml`. |
   | `system_locales` | The system languages this one is chosen for on the first start, as the start of a language tag: `["de"]` covers `de-DE` and `de-AT`. |

3. Translate the values. Leave out what you do not translate: it stays English.
4. Run `cargo test -p creso-i18n`. The build names every key or placeholder that English does not have.

No other code changes: the language appears under **Settings → Application → Language** and on the first page of the setup. The choice
is saved as `language` in `config.toml`.

## Rules for translators

- **Placeholders** such as `{branch}` stay as they are, in any order. Do not translate the name.
- **Shortcuts** in braces, such as `{toggle_sidebar}`, become the user's keys.
- **Plurals** have one entry per form: `files = { one = "{count} file", other = "{count} files" }`.
  Forms are `one`, `few`, `many`, and `other`. Only `other` is required.
- **Do not translate** product names (CresoEdit, Creso Pilot, Remote Companion, GitHub, Codex),
  commands, file names, configuration keys, and anything in backticks.
- `library.toml` holds labels that the crates without UI return in English. Two places with the
  same English label share one translation.

## Write interface texts in code

Never write a text the user reads as a literal. Add it to `locales/en/<area>.toml` and look it up:

| Use | Code | Result |
|---|---|---|
| Text | `tr!("git.commit.title")` | `&'static str` |
| Text with values | `tr!("git.commit.done", branch, path = file.display())` | `String` |
| Plural | `tr_n!("search.results.matches", count)` | `String`, fills in `{count}` |
| Constant or table | `tr_key!("git.commit.title")`, shown with `.text()` | `Key` |
| Text with shortcuts | `shortcut_text(tr_template!("settings.files.delete"))` | `String` |
| Placeholder of an input | `.localized_placeholder(\|\| tr!("git.commit.message"), window, cx)` | follows a change of the language |
| Label from a crate without UI | `creso_i18n::library_text(mode.label())` | `&str` |

An unknown key or a wrong placeholder does not compile. Name keys `<area>.<section>.<text>`; a text
several sections share goes into `<area>.shared` or `common`. Write whole sentences with
placeholders instead of joining parts: other languages order words differently. Add the text to
every other language in the same change, and translate it again when its English meaning changes.

**Stays English, as a literal:** prompts and tool answers for agents, comments and pull requests on
GitHub, log messages, identifiers, key contexts, and values that are saved or compared. This
includes results of a Creso Pilot issue, which are posted on GitHub and given to the agent of a retry.

Never recognize an error by its English words (`err.contains("not installed")`) when it comes from
a language file. Compare it with its key: `Key::matches` and, for a text with values,
`Key::matches_with` know every language.

`scripts/check-ui-texts.py` (part of `check.sh`) reports new literals that look like interface text,
keys no code uses, and texts a language lacks (a warning only). List a literal that must stay in
`scripts/ui-texts-allowlist.txt`.

## Find untranslated texts

Debug builds have a pseudo language. Set `language = "en-XA"` in `config.toml` or choose it in
**Settings → Application**: every text from the language files appears accented and in brackets. A plain
text comes from somewhere else.

## Known limits

- Error details and messages the crates without UI, the agents, Git, or the operating system produce
  stay English inside a translated sentence.
- Texts already written, such as notices in a chat, keep the language they were created in.
- Extensions bring their own texts.
- The Remote Companion page is English.
- On macOS, the list of open windows that the system adds to the menu **Window** is missing in a
  translated menu bar, because the UI framework only recognizes the English title.
