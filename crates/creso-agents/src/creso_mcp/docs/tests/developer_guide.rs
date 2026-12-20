//! The extension developer guide in `search_docs` and `get_doc`.

use serde_json::json;

use super::super::index::{DocIndex, anchor_of};
use super::super::sources::{DocSource, Excerpt, github_url, is_relative, resolve_links};
use super::super::{
    DEFAULT_SEARCH_RESULTS, GIT_REF, MAX_DOC_BYTES, REPOSITORY_URL, SOURCES, call_tool, lookup,
    search, topic_ids,
};
use super::ok_text;
use crate::creso_mcp::TOOL_GET_DOC;
use crate::creso_mcp::protocol::{SERVER_INSTRUCTIONS, tool_definitions};

const GUIDES: [&str; 2] = ["extension-api", "extension-wasm"];

/// Every Markdown link target of `markdown` outside code fences.
fn link_targets(markdown: &str) -> Vec<&str> {
    let mut targets = Vec::new();
    let mut in_fence = false;
    for line in markdown.lines() {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let mut rest = line;
        while let Some(open) = rest.find("](") {
            let after = rest.get(open + 2..).unwrap_or_default();
            let end = after
                .find(|c: char| c == ')' || c.is_whitespace())
                .unwrap_or(after.len());
            targets.push(after.get(..end).unwrap_or_default());
            rest = after.get(end..).unwrap_or_default();
        }
    }
    targets
}

#[test]
fn guides_are_indexed_and_listed() {
    let index = DocIndex::get();
    for id in GUIDES {
        assert!(topic_ids().contains(&id), "{id}");
        assert!(index.sections_of(id).count() > 5, "{id} has few sections");
    }
    let unknown = super::err_text(call_tool(TOOL_GET_DOC, &json!({ "topic": "nope" })));
    assert!(GUIDES.iter().all(|id| unknown.contains(id)), "{unknown}");
}

#[test]
fn developer_queries_find_the_guide() {
    // Clearly about building extensions: the guide comes first.
    for query in [
        "build extension",
        "extension.toml",
        "publish extension",
        "wasm editor command",
    ] {
        let hits = search(query, DEFAULT_SEARCH_RESULTS);
        assert!(
            hits.first().is_some_and(|hit| GUIDES.contains(&hit.topic)),
            "{query}: {hits:?}"
        );
    }
    // Also a user subject: the guide is among the results.
    for query in ["status bar item", "language tool"] {
        let hits = search(query, DEFAULT_SEARCH_RESULTS);
        assert!(
            hits.iter().any(|hit| GUIDES.contains(&hit.topic)),
            "{query}: {hits:?}"
        );
    }
}

#[test]
fn user_queries_still_rank_the_user_topic_first() {
    for query in ["install extension", "extension settings"] {
        let hits = search(query, DEFAULT_SEARCH_RESULTS);
        assert_eq!(
            hits.first().map(|hit| hit.topic),
            Some("extensions"),
            "{query}: {hits:?}"
        );
    }
}

#[test]
fn embedded_guides_have_no_relative_links() {
    let index = DocIndex::get();
    for source in SOURCES {
        let Some(topic) = index.topic(source.id) else {
            continue;
        };
        for target in link_targets(topic.markdown) {
            assert!(
                !is_relative(target),
                "{} keeps the relative link {target}",
                source.id
            );
        }
    }
    let guide = lookup("extension-api", None).unwrap_or_default();
    assert!(guide.contains(&format!(
        "]({REPOSITORY_URL}/blob/{GIT_REF}/crates/creso-extension-api/template)"
    )));
    // The source files keep their relative links for GitHub.
    let source = SOURCES.iter().find(|source| source.id == "extension-api");
    assert!(source.is_some_and(|source| source.markdown.contains("](../crates/")));
}

#[test]
fn in_page_anchors_open_with_get_doc() {
    for id in GUIDES {
        let text = lookup(id, None).unwrap_or_default();
        for target in link_targets(text) {
            if let Some(anchor) = target.strip_prefix('#') {
                assert!(
                    lookup(id, Some(anchor)).is_ok(),
                    "{id}: anchor #{anchor} has no heading"
                );
            }
        }
    }
    let section = ok_text(call_tool(
        TOOL_GET_DOC,
        &json!({ "topic": "extension-api", "heading": "#text-buffer-editors" }),
    ));
    assert!(section.starts_with("### Text buffer editors"), "{section}");
    assert_eq!(
        anchor_of("Session protocol v1 (foundation)"),
        "session-protocol-v1-foundation"
    );
    assert_eq!(
        anchor_of("Menus, conditions and shortcuts"),
        "menus-conditions-and-shortcuts"
    );
}

#[test]
fn whole_guide_is_capped_with_a_hint_and_sections_fit() {
    let whole = ok_text(call_tool(
        TOOL_GET_DOC,
        &json!({ "topic": "extension-api" }),
    ));
    assert!(whole.starts_with("# Build a Rust extension"));
    assert!(whole.len() < MAX_DOC_BYTES + 2048, "{}", whole.len());
    assert!(
        whole.contains("`heading` set to one of:") && whole.contains("Language tools"),
        "{}",
        whole.get(MAX_DOC_BYTES..).unwrap_or_default()
    );
    for id in GUIDES {
        for section in DocIndex::get().sections_of(id).skip(1) {
            assert!(
                section.markdown().len() <= MAX_DOC_BYTES,
                "{id} › {}",
                section.heading
            );
        }
    }
}

#[test]
fn wasm_guide_keeps_only_the_developer_part() {
    let text = lookup("extension-wasm", None).unwrap_or_default();
    assert!(text.starts_with("# "));
    assert!(text.contains("## Develop Wasm extensions"));
    assert!(text.contains("## Publish to the online catalog"));
    assert!(!text.contains("## Install Image Editor"));
}

#[test]
fn links_resolve_against_the_file_and_keep_anchors() {
    let url = |target: &str, base: &str| github_url(target, base, "v1.2.3");
    let blob = format!("{REPOSITORY_URL}/blob/v1.2.3");
    assert_eq!(
        url("../crates/a/src/lib.rs", "docs"),
        Some(format!("{blob}/crates/a/src/lib.rs"))
    );
    assert_eq!(
        url("tables/extension.toml", "extensions"),
        Some(format!("{blob}/extensions/tables/extension.toml"))
    );
    assert_eq!(
        url("../docs/extension-api.md#language-tools", "extensions"),
        Some(format!("{blob}/docs/extension-api.md#language-tools"))
    );
    assert_eq!(
        url("./x/../y.md", "docs"),
        Some(format!("{blob}/docs/y.md"))
    );
    assert_eq!(url("#panels", "docs"), None);
    assert_eq!(url("https://example.com/a", "docs"), None);
    assert_eq!(url("../../outside", "docs"), None);

    let text = "See [a](../a.rs) and [b](#b \"title\").\n```\n[c](../c.rs)\n```\n";
    assert_eq!(
        resolve_links(text, "docs", "main"),
        format!(
            "See [a]({REPOSITORY_URL}/blob/main/a.rs) and [b](#b \"title\").\n```\n[c](../c.rs)\n```\n"
        )
    );
}

#[test]
fn excerpts_start_at_their_heading_under_a_new_title() {
    let source = DocSource {
        id: "sample",
        path: "extensions/README.md",
        markdown: "# All\n\n## Install\n\nUse it.\n\n## Develop\n\nSee [x](x/main.rs).\n",
        excerpt: Some(Excerpt {
            title: "Develop",
            from: "## Develop",
        }),
    };
    assert_eq!(
        source.prepare("main"),
        format!(
            "# Develop\n\n## Develop\n\nSee [x]({REPOSITORY_URL}/blob/main/extensions/x/main.rs).\n"
        )
    );
}

#[test]
fn tools_mention_building_extensions() {
    assert!(SERVER_INSTRUCTIONS.contains("building CresoEdit extensions"));
    let definitions = tool_definitions();
    let search_description = definitions
        .as_array()
        .and_then(|tools| {
            tools
                .iter()
                .find(|tool| tool.get("name") == Some(&json!("search_docs")))
        })
        .and_then(|tool| tool.get("description"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    assert!(search_description.contains("extension developer guide"));
}
