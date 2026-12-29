use super::language_of;
use crate::phrases::Language::{
    Chinese, English, French, German, Italian, Japanese, Korean, Portuguese, Russian, Spanish,
};

#[test]
fn every_language_is_recognized_despite_english_terms() {
    for (language, text) in [
        (
            German,
            "Der Pull Request ist gemerged und die Tests sind grün.",
        ),
        (
            German,
            "Ich habe den Branch gepusht, aber das Review fehlt noch.",
        ),
        (German, "Der Status des Builds: alles okay."),
        (
            English,
            "I fixed the bug in the parser, and all tests pass now.",
        ),
        (English, "Done. The README has a new section."),
        (English, "Do not merge."),
        (English, "Wide panes look as before."),
        (
            French,
            "J'ai corrigé le bug dans le parser et les tests passent.",
        ),
        (
            French,
            "La pull request est prête, mais il manque une review.",
        ),
        (Spanish, "He corregido el bug y los tests ya pasan."),
        (
            Spanish,
            "La pull request está lista, pero falta una review.",
        ),
        (
            Italian,
            "Ho corretto il bug nel parser e i test sono verdi.",
        ),
        (Italian, "La pull request è pronta, ma manca una review."),
        (
            Portuguese,
            "Corrigi o bug no parser e os testes estão passando.",
        ),
        (
            Portuguese,
            "O pull request está pronto, mas falta uma review.",
        ),
        (
            Russian,
            "Я исправил баг в parser, и все тесты теперь проходят.",
        ),
        (Russian, "Pull request готов, но review ещё нет."),
        (Chinese, "我修复了 parser 里的 bug，所有测试都通过了。"),
        (Chinese, "好的。"),
        (Chinese, "已把 CallChoice 改成 enum，并更新了 tests。"),
        (
            Japanese,
            "parser のバグを修正しました。テストはすべて通っています。",
        ),
        (Japanese, "完了です。"),
        (
            Korean,
            "parser의 버그를 수정했고 모든 테스트가 통과했습니다.",
        ),
        (Korean, "네."),
    ] {
        assert_eq!(language_of(text), Some(language), "{text}");
    }
}

#[test]
fn a_quote_does_not_change_the_language() {
    for (language, text) in [
        (
            English,
            "I added the string 設定を保存しました to the list of the texts.",
        ),
        (English, "The label 设置 is now translated."),
        (German, "Die Taste heißt jetzt 저장 und ist übersetzt."),
        (
            Chinese,
            "按钮“はい”现在可以正常使用了，其他的按钮没有变化。",
        ),
    ] {
        assert_eq!(language_of(text), Some(language), "{text}");
    }
}

#[test]
fn anything_else_is_left_to_the_voice() {
    for text in [
        "",
        "42",
        "cargo test",
        "Fertig.",
        "Es läuft.",
        "Ajout des tests.",
        "No conflicts.",
        "Готово.",
        "Workers die quickly.",
        // Ukrainian and Bulgarian
        "Я виправив помилку, і тести проходять.",
        "Тестовете минават и всичко е готово за преглед.",
        "De tests zijn groen en de build werkt.",
        "De build is klaar en je kunt de branch mergen.",
        "Testy przeszły, a kod na serwerze działa.",
        "Poprawiłem błąd w parserze i wszystkie testy są zielone.",
        "Opravil jsem chybu v parseru a všechny testy prošly.",
        "Am corectat eroarea din parser și toate testele trec acum.",
        "He corregit l'error del parser i totes les proves passen, però falta la revisió.",
        "Jag har rättat felet i parsern och alla tester går igenom.",
        "Parser hatasını düzelttim ve tüm testler şimdi geçiyor.",
    ] {
        assert_eq!(language_of(text), None, "{text}");
    }
}
