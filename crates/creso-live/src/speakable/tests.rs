use proptest::prelude::*;

use super::{Piece, Speakable};

fn say(text: &str) -> Piece {
    Piece::Say(text.to_owned())
}

fn all(text: &str) -> Vec<Piece> {
    let mut speakable = Speakable::new("Link");
    let mut pieces = speakable.push(text);
    pieces.extend(speakable.finish());
    pieces
}

#[test]
fn a_sentence_is_ready_while_the_next_one_is_written() {
    let mut speakable = Speakable::new("Link");
    assert_eq!(speakable.push("Moment, ich"), []);
    assert_eq!(speakable.push(" schaue nach."), [], "might be 3.5");
    assert_eq!(speakable.push(" Zwei"), [say("Moment, ich schaue nach.")]);
    assert_eq!(speakable.finish(), [say("Zwei")]);
    assert_eq!(speakable.finish(), []);
}

#[test]
fn abbreviations_numbers_and_versions_do_not_end_a_sentence() {
    assert_eq!(
        all("The answer is 42. Next sentence."),
        [say("The answer is 42."), say("Next sentence.")]
    );
    assert_eq!(
        all("Das ist z.B. am 3. Mai in v4.5.0 fertig. Danach geht es weiter."),
        [
            say("Das ist z.B. am 3. Mai in v4.5.0 fertig."),
            say("Danach geht es weiter.")
        ]
    );
    assert_eq!(
        all("Fertig seit 2026. Gut."),
        [say("Fertig seit 2026."), say("Gut.")]
    );
}

#[test]
fn dates_and_long_numbers_are_not_shortened() {
    for text in [
        "On 12/31/2026 the count was 123456789012345 (12/31/2026).",
        "3. Mai 2026, heute ist es soweit.",
    ] {
        assert_eq!(all(text), [say(text)], "{text}");
    }
}

#[test]
fn code_and_tables_are_announced_once_and_left_out() {
    let text = "So geht es:\n```rust\nfn main() { panic!(); }\n\nlet x = 1.\n```\nFertig.\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nDas war es.";
    assert_eq!(
        all(text),
        [
            say("So geht es:"),
            Piece::Code,
            say("Fertig."),
            Piece::Table,
            say("Das war es.")
        ]
    );
}

#[test]
fn a_tiny_sentence_is_spoken_with_the_next_one() {
    let mut speakable = Speakable::new("Link");
    assert_eq!(speakable.push("Gerne. Ich"), []);
    assert_eq!(
        speakable.push(" starte einen Chat. Okay. "),
        [say("Gerne. Ich starte einen Chat.")]
    );
    assert_eq!(speakable.finish(), [say("Okay.")]);
}

#[test]
fn an_unfinished_code_block_is_never_spoken() {
    let mut speakable = Speakable::new("Link");
    assert_eq!(speakable.push("``"), []);
    assert_eq!(speakable.push("`sh"), []);
    assert_eq!(speakable.push("\nrm -rf /"), [Piece::Code]);
    assert_eq!(speakable.finish(), []);
}

#[test]
fn markdown_links_paths_and_hashes_are_shortened() {
    assert_eq!(
        all(
            "- **Fertig:** siehe [PR 12](https://example.com/12) und `crates/creso-live/src/lib.rs`."
        ),
        [say("Fertig: siehe PR 12 und lib.rs.")]
    );
    assert_eq!(
        all("Commit 0d3f2ba2ab12cd34 liegt auf https://example.com/a.b. Tests und/oder Doku ✅"),
        [say("Commit liegt auf Link."), say("Tests und/oder Doku")]
    );
    assert_eq!(
        all("## Stand\n1. Erstens\n2. Zweitens"),
        [say("Stand Erstens Zweitens")]
    );
    assert_eq!(all("---\n✅\n"), []);
}

#[test]
fn a_text_without_an_end_is_cut_between_words() {
    let pieces = all(&"wort ".repeat(100));
    assert!(pieces.len() > 1);
    for piece in pieces {
        let Piece::Say(text) = piece else {
            continue;
        };
        assert!(text.chars().count() <= super::LONGEST_SENTENCE);
        assert!(text.split(' ').all(|word| word == "wort"));
    }
}

#[test]
fn sentences_end_without_a_space_in_chinese_and_japanese() {
    let mut speakable = Speakable::new("链接");
    assert_eq!(
        speakable.push("我修复了这个错误。"),
        [],
        "a quote may follow"
    );
    assert_eq!(speakable.push("现在"), [say("我修复了这个错误。")]);
    assert_eq!(speakable.push("运行测试！要"), [say("现在运行测试！")]);
    assert_eq!(speakable.push("我提交吗？"), [], "the end is not there yet");
    assert_eq!(speakable.finish(), [say("要我提交吗？")]);
    for (text, expected) in [
        (
            "テストは通りました。次に何をしますか？教えてください！",
            vec![
                "テストは通りました。",
                "次に何をしますか？",
                "教えてください！",
            ],
        ),
        (
            "他说：“测试已经通过了。”然后就提交了代码。",
            vec!["他说：“测试已经通过了。”", "然后就提交了代码。"],
        ),
        (
            "真的已经修好了吗？！是的，已经修好了。",
            vec!["真的已经修好了吗？！", "是的，已经修好了。"],
        ),
        (
            "版本是v4.5.0，已经发布了!接下来更新文档。",
            vec!["版本是v4.5.0，已经发布了!", "接下来更新文档。"],
        ),
        (
            "测试已经通过了。“合并”按钮现在可以用了。",
            vec!["测试已经通过了。", "“合并”按钮现在可以用了。"],
        ),
        // Too short by itself.
        ("好的。我来运行测试。", vec!["好的。我来运行测试。"]),
    ] {
        let expected: Vec<Piece> = expected.into_iter().map(say).collect();
        assert_eq!(all(text), expected, "{text}");
    }
}

#[test]
fn sentences_end_in_the_languages_with_spaces() {
    for (first, second) in [
        (
            "La branche est prête, n'est-ce pas ?",
            "Oui, tout est vert.",
        ),
        (
            "Le bouton se trouve p. ex. ici, dans la page.",
            "C'est tout pour ça.",
        ),
        ("¿Quieres que lo suba ahora?", "¡Los tests ya pasan!"),
        ("Ho corretto file, test ecc. nel ramo.", "Adesso è verde."),
        ("Os testes passaram.", "Não falta mais nada."),
        ("Исправил тесты, т.е. всё готово.", "Можно сливать ветку."),
        ("테스트를 모두 고쳤어요.", "이제 병합해도 돼요."),
        ("아직은 병합하면 안 돼.", "테스트가 실패했어."),
    ] {
        assert_eq!(all(&format!("{first} {second}")), [say(first), say(second)]);
    }
}

#[test]
fn paths_and_addresses_inside_run_on_text_do_not_take_it_along() {
    for (text, expected) in [
        (
            "请查看crates/live/src/main.rs中的代码。",
            "请查看main.rs中的代码。",
        ),
        (
            "详见https://example.com/a/b。测试在**这里**：`cargo test`。",
            "详见链接。测试在这里：cargo test。",
        ),
        ("请看 /home/u/文档/readme.md 。", "请看 readme.md 。"),
        ("请看 docs/文档/readme.md", "请看 readme.md"),
        ("读/写/删除都已经正常了。", "读/写/删除都已经正常了。"),
        ("src/main.rs를 수정했습니다.", "main.rs를 수정했습니다."),
        ("1. 第一步已经完成了", "第一步已经完成了"),
    ] {
        let said: String = super::pieces_of(text, "链接")
            .into_iter()
            .map(|piece| match piece {
                Piece::Say(text) => text,
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(said, expected);
    }
}

#[test]
fn a_long_chinese_or_korean_sentence_is_cut_at_a_comma() {
    let text = format!("{}。", "这是一个使用 Rust 编写的很长的句子，".repeat(8));
    let pieces = all(&text);
    assert!(pieces.len() > 1);
    let mut whole = String::new();
    for piece in &pieces {
        let Piece::Say(part) = piece else {
            continue;
        };
        assert!(
            crate::script::spoken_length(part) <= super::LONGEST_SENTENCE,
            "{part}"
        );
        assert!(part.ends_with(['，', '。']), "{part}");
        whole.push_str(part);
    }
    assert_eq!(whole, text);
    let text = "이 문장은 아주 길고 쉼표가 있어서, ".repeat(8);
    for piece in all(&text) {
        assert!(
            matches!(&piece, Piece::Say(part) if part.ends_with(',')),
            "{piece:?}"
        );
    }
}

proptest! {
    /// How the reply is cut into deltas does not change what is said.
    #[test]
    fn deltas_do_not_matter(text in "[a-z0-9 .!?`|*#\n测か네。！？，”]{0,120}", cut in 1_usize..9) {
        let mut speakable = Speakable::new("Link");
        let chars: Vec<char> = text.chars().collect();
        let mut pieces = Vec::new();
        for chunk in chars.chunks(cut) {
            pieces.extend(speakable.push(&chunk.iter().collect::<String>()));
        }
        pieces.extend(speakable.finish());
        prop_assert_eq!(pieces, all(&text));
    }
}
