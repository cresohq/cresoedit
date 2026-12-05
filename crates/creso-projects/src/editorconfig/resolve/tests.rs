use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_core::LineEnding;

use super::{EditorConfigProperties, IndentStyle, Indentation, resolve_properties};
use crate::editorconfig::EditorConfigFile;

fn resolve(files: &[(&str, &str)], path: &str) -> EditorConfigProperties {
    let files: HashMap<PathBuf, Arc<EditorConfigFile>> = files
        .iter()
        .map(|(dir, text)| (PathBuf::from(dir), Arc::new(EditorConfigFile::parse(text))))
        .collect();
    resolve_properties(Path::new(path), |dir| files.get(dir).cloned())
}

fn raw(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn closer_files_and_later_sections_win() {
    let props = resolve(
        &[
            (
                "/repo",
                "root = true\n[*]\nindent_size = 4\nend_of_line = lf\n[*.rs]\nindent_size = 2\n",
            ),
            ("/repo/web", "[*]\nindent_size = 8\nend_of_line = crlf\n"),
        ],
        "/repo/web/app.rs",
    );
    assert_eq!(props.indent_size, Some(8));
    assert_eq!(props.end_of_line, Some(LineEnding::Crlf));

    let props = resolve(
        &[("/repo", "[*]\nindent_size = 4\n[*.rs]\nindent_size = 2\n")],
        "/repo/src/main.rs",
    );
    assert_eq!(props.indent_size, Some(2));
}

#[test]
fn root_true_stops_the_search() {
    let props = resolve(
        &[
            (
                "/",
                "[*]\ninsert_final_newline = true\nindent_style = tab\n",
            ),
            ("/repo", "root = true\n[*]\nindent_style = space\n"),
        ],
        "/repo/a.txt",
    );
    assert_eq!(props.indent_style, Some(IndentStyle::Space));
    assert_eq!(props.insert_final_newline, None);

    let props = resolve(
        &[
            ("/", "[*]\ninsert_final_newline = true\n"),
            ("/repo", "[*]\nindent_style = space\n"),
        ],
        "/repo/a.txt",
    );
    assert_eq!(props.insert_final_newline, Some(true));
}

#[test]
fn anchored_globs_are_relative_to_their_file() {
    let props = resolve(
        &[("/repo", "[src/*.rs]\ntrim_trailing_whitespace = true\n")],
        "/repo/src/lib.rs",
    );
    assert_eq!(props.trim_trailing_whitespace, Some(true));
    let props = resolve(
        &[("/repo", "[src/*.rs]\ntrim_trailing_whitespace = true\n")],
        "/repo/other/src/lib.rs",
    );
    assert_eq!(props.trim_trailing_whitespace, None);
}

#[test]
fn unset_removes_an_inherited_value() {
    let props = resolve(
        &[
            (
                "/repo",
                "root = true\n[*]\ntrim_trailing_whitespace = true\n",
            ),
            ("/repo/docs", "[*.md]\ntrim_trailing_whitespace = unset\n"),
        ],
        "/repo/docs/a.md",
    );
    assert!(props.is_empty());
}

#[test]
fn tab_defaults_follow_the_spec() {
    let props =
        EditorConfigProperties::from_raw(&raw(&[("indent_style", "tab"), ("tab_width", "8")]));
    assert_eq!(props.indent_size, Some(8));
    assert_eq!(props.tab_width, Some(8));

    let props = EditorConfigProperties::from_raw(&raw(&[("indent_size", "3")]));
    assert_eq!(props.tab_width, Some(3));

    let props = EditorConfigProperties::from_raw(&raw(&[("indent_size", "tab")]));
    assert_eq!((props.indent_size, props.tab_width), (None, None));

    let props = EditorConfigProperties::from_raw(&raw(&[
        ("indent_size", "0"),
        ("end_of_line", "cr"),
        ("insert_final_newline", "maybe"),
    ]));
    assert!(props.is_empty());
}

#[test]
fn indentation_for_the_editor() {
    let none = EditorConfigProperties::default();
    assert_eq!(none.indentation(4), None);

    let tabs = EditorConfigProperties::from_raw(&raw(&[("indent_style", "tab")]));
    assert_eq!(
        tabs.indentation(4),
        Some(Indentation {
            size: 4,
            hard_tabs: true
        })
    );

    let tabs = EditorConfigProperties::from_raw(&raw(&[
        ("indent_style", "tab"),
        ("indent_size", "2"),
        ("tab_width", "8"),
    ]));
    assert_eq!(
        tabs.indentation(4),
        Some(Indentation {
            size: 8,
            hard_tabs: true
        })
    );

    let spaces =
        EditorConfigProperties::from_raw(&raw(&[("indent_style", "space"), ("tab_width", "8")]));
    assert_eq!(
        spaces.indentation(4),
        Some(Indentation {
            size: 4,
            hard_tabs: false
        })
    );

    let tab_width_only = EditorConfigProperties::from_raw(&raw(&[("tab_width", "8")]));
    assert_eq!(
        tab_width_only.indentation(4),
        Some(Indentation {
            size: 8,
            hard_tabs: false
        })
    );

    let spaces = EditorConfigProperties::from_raw(&raw(&[("indent_size", "2")]));
    assert_eq!(
        spaces.indentation(4),
        Some(Indentation {
            size: 2,
            hard_tabs: false
        })
    );
}
