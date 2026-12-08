use super::{EditRequest, ReplyError, build_prompt, extract_replacement};
use crate::inline_edit::target::TargetText;

fn text(selection: &str) -> TargetText {
    TargetText {
        before: String::from("fn main() {\n    "),
        selection: String::from(selection),
        after: String::from("\n}"),
        lines: format!("    {selection}"),
    }
}

#[test]
fn the_prompt_names_the_instruction_language_file_and_context() {
    let text = text("let x = load();");
    let prompt = build_prompt(&EditRequest {
        instruction: "  add error handling \n",
        language: "Rust",
        file_name: Some("main.rs"),
        text: &text,
    });
    assert!(prompt.contains("Language: Rust\nFile: main.rs\nInstruction: add error handling\n"));
    assert!(prompt.contains("<before>\nfn main() {\n    </before>"));
    assert!(prompt.contains("<selection>let x = load();</selection>"));
    assert!(prompt.contains("<after>\n}\n</after>"));
    assert!(prompt.contains("do not use tools"));
    assert!(prompt.contains("Reply with the new text for the selection."));
}

#[test]
fn an_empty_selection_asks_for_code_to_insert() {
    let text = text("");
    let prompt = build_prompt(&EditRequest {
        instruction: "write a loop",
        language: "Plain Text",
        file_name: None,
        text: &text,
    });
    assert!(prompt.contains("The selection is empty"));
    assert!(!prompt.contains("File:"));
}

#[test]
fn the_first_code_block_is_the_replacement() {
    let reply = "Here you go:\n\n```rust\n    let x = load()?;\n```\n\nAnd ```also``` this:\n```\nother\n```";
    assert_eq!(
        extract_replacement(reply, "    let x = load();"),
        Ok(String::from("    let x = load()?;"))
    );
}

#[test]
fn a_longer_fence_keeps_inner_fences() {
    let reply = "````md\n```\ncode\n```\n````";
    assert_eq!(
        extract_replacement(reply, "x"),
        Ok(String::from("```\ncode\n```"))
    );
}

#[test]
fn a_reply_without_a_fence_is_used_without_blank_lines() {
    assert_eq!(
        extract_replacement("\n\n    indented()\n  next()\n\n", "x"),
        Ok(String::from("    indented()\n  next()"))
    );
}

#[test]
fn echoed_selection_tags_are_removed() {
    assert_eq!(
        extract_replacement("<selection>\nnew()\n</selection>", "old()"),
        Ok(String::from("new()"))
    );
}

#[test]
fn line_breaks_follow_the_original() {
    assert_eq!(
        extract_replacement("```\na\nb\n```", "x\r\ny"),
        Ok(String::from("a\r\nb"))
    );
    assert_eq!(
        extract_replacement("```\na\n```", "x\n"),
        Ok(String::from("a\n"))
    );
    assert_eq!(
        extract_replacement("```\na\r\n```", "x"),
        Ok(String::from("a"))
    );
}

#[test]
fn an_empty_code_block_deletes_and_an_empty_reply_is_an_error() {
    assert_eq!(extract_replacement("```\n```", "x"), Ok(String::new()));
    assert_eq!(extract_replacement("  \n ", "x"), Err(ReplyError::Empty));
}

#[test]
fn an_unclosed_fence_runs_to_the_end() {
    assert_eq!(
        extract_replacement("```js\nconst a = 1;\nconst b = 2;", "x"),
        Ok(String::from("const a = 1;\nconst b = 2;"))
    );
}
