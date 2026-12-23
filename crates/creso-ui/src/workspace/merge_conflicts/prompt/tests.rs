use super::{ConflictRequest, ReplyError, build_prompt, parse_reply};

const BLOCK: &str = "<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> feature\n";

fn request(conflict: &str) -> Option<String> {
    build_prompt(&ConflictRequest {
        language: "Rust",
        file_name: Some("main.rs"),
        before: "fn main() {\n",
        after: "}",
        conflict,
    })
}

#[test]
fn a_request_holds_both_sides_their_names_and_the_code_around() {
    let prompt = request(BLOCK).unwrap_or_default();
    for part in [
        "Language: Rust\nFile: main.rs\n",
        "<before>\nfn main() {\n</before>\n",
        "<current name=\"HEAD\">\nours\n</current>\n",
        "The common base of both sides is not known.\n",
        "<incoming name=\"feature\">\ntheirs\n</incoming>\n",
        "<after>\n}\n</after>\n",
    ] {
        assert!(prompt.contains(part), "{part} in {prompt}");
    }
    // The markers themselves would only invite an answer with markers.
    assert!(!prompt.contains("<<<<<<<"));
}

#[test]
fn a_known_base_is_sent_too() {
    let prompt = request("<<<<<<< a\n1\n||||||| merged\n0\n=======\n>>>>>>> b").unwrap_or_default();
    assert!(
        prompt.contains("<base name=\"merged\">\n0\n</base>\n"),
        "{prompt}"
    );
    assert!(
        prompt.contains("<incoming name=\"b\">\n</incoming>\n"),
        "{prompt}"
    );
    assert!(!prompt.contains("is not known"));
}

#[test]
fn an_incomplete_conflict_is_not_sent() {
    assert_eq!(request("<<<<<<< a\n1\n=======\n"), None);
}

#[test]
fn the_resolution_is_taken_from_its_tags() {
    let reply = |text: &str| parse_reply(text, BLOCK);
    let both = Ok(String::from("ours\n    theirs\n"));
    assert_eq!(reply("<resolution>\nours\n    theirs\n</resolution>"), both);
    assert_eq!(
        reply("Here it is:\r\n<resolution>\r\nours\r\n    theirs\r\n</resolution>\r\nDone."),
        both
    );
    // Agents like to add a code fence.
    assert_eq!(
        reply("<resolution>\n```rust\nours\n    theirs\n```\n</resolution>"),
        both
    );
    assert_eq!(reply("```rust\nours\n    theirs\n```"), both);
}

#[test]
fn line_breaks_follow_the_conflict() {
    let crlf = BLOCK.replace('\n', "\r\n");
    assert_eq!(
        parse_reply("<resolution>\na\nb\n</resolution>", &crlf),
        Ok(String::from("a\r\nb\r\n"))
    );
    assert_eq!(
        parse_reply("<resolution>\na\nb\n</resolution>", BLOCK.trim_end()),
        Ok(String::from("a\nb"))
    );
}

#[test]
fn a_fence_that_belongs_to_the_text_stays() {
    let conflict = "<<<<<<< a\n```sh\nls\n```\n=======\n>>>>>>> b\n";
    assert_eq!(
        parse_reply("<resolution>\n```sh\nls -l\n```\n</resolution>", conflict),
        Ok(String::from("```sh\nls -l\n```\n"))
    );
}

#[test]
fn removing_the_lines_must_be_said() {
    assert_eq!(parse_reply("<remove-block/>", BLOCK), Ok(String::new()));
    assert_eq!(
        parse_reply("<resolution>\n<remove-block/>\n</resolution>", BLOCK),
        Ok(String::new())
    );
    for empty in [
        "",
        " \n",
        "<resolution>\n\n</resolution>",
        "<resolution></resolution>",
    ] {
        assert_eq!(parse_reply(empty, BLOCK), Err(ReplyError::Empty), "{empty}");
    }
}

#[test]
fn an_unusable_answer_is_refused() {
    let reply = |text: &str| parse_reply(text, BLOCK);
    assert_eq!(
        reply("<resolution>\nours\n=======\ntheirs\n</resolution>"),
        Err(ReplyError::Markers)
    );
    assert_eq!(
        reply(&format!("<resolution>\n{BLOCK}</resolution>")),
        Err(ReplyError::Markers)
    );
    // Cut off, or no resolution at all.
    for text in ["<resolution>\nours\n", "```\nours\n", "I kept both sides."] {
        assert_eq!(reply(text), Err(ReplyError::NoResolution), "{text}");
    }
}
