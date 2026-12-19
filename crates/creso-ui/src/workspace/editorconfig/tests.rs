use std::path::{Path, PathBuf};

use creso_projects::ChangedPaths;
use creso_projects::editorconfig::{EditorConfigProperties, IndentStyle, Indentation};

use super::{effective_indentation, invalidated_dirs};

#[test]
fn global_tab_size_applies_without_editorconfig() {
    assert_eq!(
        effective_indentation(None, 4, false),
        Indentation {
            size: 4,
            hard_tabs: false
        }
    );
    assert_eq!(
        effective_indentation(Some(&EditorConfigProperties::default()), 0, false),
        Indentation {
            size: 1,
            hard_tabs: false
        }
    );
}

#[test]
fn editorconfig_overrides_the_global_tab_size() {
    let props = EditorConfigProperties {
        indent_style: Some(IndentStyle::Tab),
        tab_width: Some(40),
        ..EditorConfigProperties::default()
    };
    assert_eq!(
        effective_indentation(Some(&props), 4, false),
        Indentation {
            size: 16,
            hard_tabs: true
        }
    );
    let props = EditorConfigProperties {
        indent_size: Some(2),
        ..EditorConfigProperties::default()
    };
    assert_eq!(
        effective_indentation(Some(&props), 8, false),
        Indentation {
            size: 2,
            hard_tabs: false
        }
    );
}

#[test]
fn global_tabs_apply_until_editorconfig_sets_a_style() {
    assert_eq!(
        effective_indentation(None, 4, true),
        Indentation {
            size: 4,
            hard_tabs: true
        }
    );
    let mut props = EditorConfigProperties {
        indent_size: Some(2),
        tab_width: Some(8),
        ..EditorConfigProperties::default()
    };
    assert_eq!(
        effective_indentation(Some(&props), 4, true),
        Indentation {
            size: 8,
            hard_tabs: true
        }
    );
    props.indent_style = Some(IndentStyle::Space);
    assert_eq!(
        effective_indentation(Some(&props), 4, true),
        Indentation {
            size: 2,
            hard_tabs: false
        }
    );
}

#[test]
fn only_editorconfig_changes_invalidate_directories() {
    let changed = ChangedPaths::from_paths([
        PathBuf::from("/repo/src/main.rs"),
        PathBuf::from("/repo/web/.editorconfig"),
    ]);
    assert_eq!(
        invalidated_dirs(&changed),
        Some(vec![Path::new("/repo/web")])
    );

    let unrelated = ChangedPaths::from_paths([PathBuf::from("/repo/a.rs")]);
    assert_eq!(invalidated_dirs(&unrelated), Some(Vec::new()));
}
