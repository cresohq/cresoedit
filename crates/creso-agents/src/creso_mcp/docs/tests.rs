use serde_json::{Value, json};

use super::index::{DocIndex, Section, query_words, text_words};
use super::{
    DEFAULT_SEARCH_RESULTS, DocError, DocTopic, MAX_DOC_BYTES, MAX_EXCERPT_CHARS,
    MAX_SEARCH_RESULTS, SOURCES, call_tool, capped_doc, lookup, search, topic_ids,
};
use crate::creso_mcp::protocol::{ToolCallOutcome, handle_jsonrpc_line, tool_definitions};
mod developer_guide;

use crate::creso_mcp::{
    ALL_BUILTIN_TOOLS, TOOL_GET_DOC, TOOL_SEARCH_DOCS, is_builtin_mcp_tool_name,
};

const SAMPLE: &[DocTopic] = &[
    DocTopic {
        id: "editor",
        markdown: "# Editor\n\nIntro text about editing.\n\n## Autosave\n\nAutosave writes files.\nSet `autosave_timing` to wait for a pause.\n\n### Timing\n\nThe delay is one second.\n\n## Minimap\n\nThe minimap shows the file. Autosave is unrelated.\n\n```toml\n# not a heading\nminimap = true\n```\n\n## Fonts\n\nPick a font.\n",
    },
    DocTopic {
        id: "terminal",
        markdown: "# Terminal\n\n## Shell\n\nChoose the shell the terminal starts.\n",
    },
];

fn ok_text(outcome: Option<ToolCallOutcome>) -> String {
    match outcome {
        Some(ToolCallOutcome::Ok(text)) => text,
        other => format!("unexpected outcome: {other:?}"),
    }
}

fn err_text(outcome: Option<ToolCallOutcome>) -> String {
    match outcome {
        Some(ToolCallOutcome::Err(text)) => text,
        other => format!("unexpected outcome: {other:?}"),
    }
}

#[test]
fn sections_follow_headings_outside_code_fences() {
    let index = DocIndex::build(SAMPLE);
    let headings: Vec<&str> = index
        .sections_of("editor")
        .map(|section| section.heading.as_str())
        .collect();
    assert_eq!(
        headings,
        ["Editor", "Autosave", "Timing", "Minimap", "Fonts"]
    );
    let autosave = index
        .find_heading("editor", "autosave")
        .map(Section::markdown);
    assert_eq!(
        autosave,
        Some(
            "## Autosave\n\nAutosave writes files.\nSet `autosave_timing` to wait for a pause.\n\n### Timing\n\nThe delay is one second.\n\n"
        )
    );
    assert!(
        index
            .find_heading("editor", "## Minimap")
            .is_some_and(|s| s.markdown().contains("# not a heading"))
    );
    // The title stands for the whole file.
    assert_eq!(
        index
            .find_heading("editor", "Editor")
            .map(Section::markdown),
        SAMPLE.first().map(|topic| topic.markdown)
    );
    assert!(index.find_heading("editor", "Shell").is_none());
}

#[test]
fn ranking_prefers_headings_and_more_matched_words() {
    let index = DocIndex::build(SAMPLE);
    let heading_of = |position: usize| {
        index
            .section(position)
            .map_or_else(String::new, |section| section.heading.clone())
    };
    let autosave: Vec<String> = index.rank("autosave").into_iter().map(heading_of).collect();
    assert_eq!(autosave.first().map(String::as_str), Some("Autosave"));
    assert!(autosave.contains(&String::from("Minimap")));

    // Plural and case do not matter; stop words are ignored.
    let shells: Vec<String> = index
        .rank("How do I change SHELLS")
        .into_iter()
        .map(heading_of)
        .collect();
    assert_eq!(shells, ["Shell"]);

    // A config key finds its section through the whole key and its parts.
    let key: Vec<String> = index
        .rank("autosave_timing")
        .into_iter()
        .map(heading_of)
        .collect();
    assert_eq!(key.first().map(String::as_str), Some("Autosave"));

    assert_eq!(index.rank("the of to"), Vec::<usize>::new());
    assert_eq!(index.rank("quantum"), Vec::<usize>::new());
}

#[test]
fn excerpts_show_the_matching_line_and_are_capped() {
    let index = DocIndex::build(SAMPLE);
    let section = index.find_heading("editor", "Autosave");
    assert_eq!(
        section.map(|s| s.excerpt("pause", 200)),
        Some(String::from("Set `autosave_timing` to wait for a pause."))
    );
    assert_eq!(
        section.map(|s| s.excerpt("unrelated words", 200)),
        Some(String::from("Autosave writes files."))
    );
    assert_eq!(
        section.map(|s| s.excerpt("pause", 8)),
        Some(String::from("Set `aut…"))
    );
}

#[test]
fn words_split_keys_and_drop_plurals() {
    assert_eq!(
        text_words("git.allow_force_push Settings"),
        [
            "git",
            "allow",
            "force",
            "push",
            "allow_force_push",
            "setting"
        ]
    );
    assert_eq!(query_words("How do I use the entries"), ["use", "entry"]);
}

#[test]
fn every_topic_has_a_title_and_sections() {
    let index = DocIndex::get();
    for source in SOURCES {
        let topic = index.topic(source.id);
        assert!(topic.is_some(), "{} is not indexed", source.id);
        let Some(topic) = topic else { continue };
        assert!(
            topic.markdown.starts_with("# "),
            "{} must start with a title",
            topic.id
        );
        assert!(
            index.sections_of(topic.id).count() > 1,
            "{} has no sections",
            topic.id
        );
        let mut headings: Vec<String> = index
            .sections_of(topic.id)
            .map(|section| section.heading.to_lowercase())
            .collect();
        let count = headings.len();
        headings.sort();
        headings.dedup();
        assert_eq!(headings.len(), count, "{} repeats a heading", topic.id);
        // Asking for a heading always returns the whole section.
        for section in index.sections_of(topic.id).skip(1) {
            assert!(
                section.markdown().len() <= MAX_DOC_BYTES,
                "{} › {} is too long for get_doc",
                topic.id,
                section.heading
            );
        }
    }
    assert_eq!(topic_ids().len(), SOURCES.len());
}

#[test]
fn search_finds_real_documentation() {
    let hits = search("emacs keymap preset", DEFAULT_SEARCH_RESULTS);
    assert!(
        hits.iter().any(|hit| hit.topic == "keyboard-shortcuts"),
        "{hits:?}"
    );
    let hits = search("pair phone qr code", DEFAULT_SEARCH_RESULTS);
    assert_eq!(
        hits.first().map(|hit| hit.topic),
        Some("remote-companion"),
        "{hits:?}"
    );
    for hit in hits {
        assert!(hit.excerpt.chars().count() <= MAX_EXCERPT_CHARS + 1);
    }
}

#[test]
fn search_finds_the_theme_format() {
    for query in [
        "create a theme",
        "theme format",
        "syntax colors",
        "editor background color theme",
    ] {
        let hits = search(query, DEFAULT_SEARCH_RESULTS);
        assert_eq!(
            hits.first().map(|hit| hit.topic),
            Some("themes"),
            "{query}: {hits:?}"
        );
    }
}

#[test]
fn search_tool_validates_and_limits() {
    assert!(err_text(call_tool(TOOL_SEARCH_DOCS, &json!({}))).contains("query"));
    assert!(err_text(call_tool(TOOL_SEARCH_DOCS, &json!({ "query": "  " }))).contains("query"));

    let text = ok_text(call_tool(
        TOOL_SEARCH_DOCS,
        &json!({ "query": "settings", "limit": 500 }),
    ));
    let payload: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let results = payload
        .get("results")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    assert!(results > 0 && results <= MAX_SEARCH_RESULTS, "{results}");

    let text = ok_text(call_tool(
        TOOL_SEARCH_DOCS,
        &json!({ "query": "settings", "limit": 2 }),
    ));
    let payload: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    assert_eq!(
        payload
            .get("results")
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(2)
    );
    let first = payload.pointer("/results/0");
    assert!(
        first
            .and_then(|hit| hit.get("topic"))
            .is_some_and(Value::is_string)
    );
    assert!(
        first
            .and_then(|hit| hit.get("heading"))
            .is_some_and(Value::is_string)
    );
    assert!(
        first
            .and_then(|hit| hit.get("excerpt"))
            .is_some_and(Value::is_string)
    );

    let text = ok_text(call_tool(TOOL_SEARCH_DOCS, &json!({ "query": "zzqx" })));
    let payload: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    assert_eq!(payload.get("results"), Some(&json!([])));
    assert_eq!(payload.get("topics"), Some(&json!(topic_ids())));
}

#[test]
fn get_doc_returns_topics_and_sections() {
    let whole = ok_text(call_tool(TOOL_GET_DOC, &json!({ "topic": "Settings" })));
    assert!(whole.starts_with("# "));
    let section = ok_text(call_tool(
        TOOL_GET_DOC,
        &json!({ "topic": "remote-companion", "heading": "pairing a device" }),
    ));
    assert!(section.starts_with("## Pairing a device"), "{section}");
    assert_eq!(
        lookup("remote-companion", Some("")),
        lookup("remote-companion", None)
    );
    assert!(call_tool("get_editor_state", &json!({})).is_none());
}

#[test]
fn get_doc_reports_unknown_topics_and_headings() {
    assert_eq!(
        lookup("nope", None),
        Err(DocError::UnknownTopic(String::from("nope")))
    );
    let topic = err_text(call_tool(TOOL_GET_DOC, &json!({ "topic": "nope" })));
    assert!(
        topic.contains("Unknown topic `nope`") && topic.contains("settings"),
        "{topic}"
    );
    let missing = err_text(call_tool(TOOL_GET_DOC, &json!({})));
    assert!(missing.contains("`topic` is required"), "{missing}");
    let heading = err_text(call_tool(
        TOOL_GET_DOC,
        &json!({ "topic": "updates", "heading": "Nope" }),
    ));
    assert!(
        heading.contains("has no heading `Nope`") && heading.contains("Headings:"),
        "{heading}"
    );
}

#[test]
fn documents_are_capped() {
    let long = "é".repeat(MAX_DOC_BYTES);
    let capped = capped_doc(&long, MAX_DOC_BYTES, &[]);
    assert!(capped.contains("[Truncated at"));
    assert!(capped.len() < MAX_DOC_BYTES + 100);
    assert_eq!(capped_doc("short", MAX_DOC_BYTES, &["A"]), "short");
    let hinted = capped_doc(&long, MAX_DOC_BYTES, &["Views", "Panels"]);
    assert!(
        hinted.ends_with("`heading` set to one of: Views | Panels.]"),
        "{hinted}"
    );
}

#[test]
fn doc_tools_are_listed_read_only_and_auto_approved() {
    assert!(ALL_BUILTIN_TOOLS.contains(&TOOL_SEARCH_DOCS));
    assert!(ALL_BUILTIN_TOOLS.contains(&TOOL_GET_DOC));
    assert!(is_builtin_mcp_tool_name("mcp__cresoedit__search_docs"));
    assert!(is_builtin_mcp_tool_name("cresoedit/get_doc"));
    let definitions = tool_definitions();
    let find = |name: &str| {
        definitions
            .as_array()
            .and_then(|tools| {
                tools
                    .iter()
                    .find(|tool| tool.get("name") == Some(&json!(name)))
            })
            .cloned()
            .unwrap_or(Value::Null)
    };
    let search_tool = find(TOOL_SEARCH_DOCS);
    assert_eq!(
        search_tool.pointer("/inputSchema/required"),
        Some(&json!(["query"]))
    );
    assert_eq!(
        search_tool.pointer("/annotations/readOnlyHint"),
        Some(&json!(true))
    );
    let get_tool = find(TOOL_GET_DOC);
    assert_eq!(
        get_tool.pointer("/inputSchema/required"),
        Some(&json!(["topic"]))
    );
    let description = get_tool
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("");
    assert!(topic_ids().iter().all(|id| description.contains(id)));
}

#[test]
fn bridge_answers_doc_calls_through_json_rpc() {
    let reply = handle_jsonrpc_line(
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"get_doc","arguments":{"topic":"updates"}}}"#,
        "3.2.0",
        &mut |tool, arguments| {
            call_tool(tool, arguments)
                .unwrap_or_else(|| ToolCallOutcome::Err(String::from("socket")))
        },
    );
    assert_eq!(
        reply.as_ref().and_then(|v| v.pointer("/result/isError")),
        Some(&json!(false))
    );
    let text = reply
        .as_ref()
        .and_then(|v| v.pointer("/result/content/0/text"))
        .and_then(Value::as_str)
        .unwrap_or("");
    assert!(text.starts_with("# "), "{text}");
}

#[test]
fn every_user_doc_file_is_a_topic() -> std::io::Result<()> {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/user");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if let Some(id) = name.strip_suffix(".md")
            && id != "README"
        {
            files.push(id.to_owned());
        }
    }
    files.sort();
    let mut ids: Vec<String> = SOURCES
        .iter()
        .filter(|source| source.path.starts_with("docs/user/"))
        .map(|source| source.id.to_owned())
        .collect();
    ids.sort();
    assert_eq!(files, ids, "docs/user/*.md and SOURCES differ");
    Ok(())
}
