//! Notices when the agent only said that it is going to look, without an answer.

/// A longer reply says more than that the agent is going to look.
const LONGEST_ANNOUNCEMENT: usize = 60;

/// How somebody begins who is going to look. For all languages together: agents mix them.
const ANNOUNCING: &[&str] = &[
    // German
    "ich schaue",
    "ich schau",
    "ich sehe nach",
    "ich sehe mal",
    "ich gucke",
    "ich prüfe",
    "ich checke",
    "lass mich",
    "moment",
    "einen moment",
    "sekunde",
    "eine sekunde",
    // English
    "let me",
    "one moment",
    "one second",
    "i'll look",
    "i'll check",
    "i will look",
    "i will check",
    "i'm looking",
    "i'm checking",
    // French
    "je regarde",
    "je vérifie",
    "je vais regarder",
    "je vais voir",
    "je vais vérifier",
    "laisse-moi",
    "laissez-moi",
    "un instant",
    "un moment",
    "une seconde",
    // Spanish
    "déjame",
    "voy a mirar",
    "voy a ver",
    "voy a comprobar",
    "voy a revisar",
    "lo miro",
    "lo reviso",
    "un momento",
    "un segundo",
    // Italian, which shares "un momento" with Spanish
    "fammi",
    "lasciami",
    "ora controllo",
    "controllo subito",
    "ora guardo",
    "guardo subito",
    "do un'occhiata",
    "un attimo",
    "un secondo",
    // Portuguese
    "deixa eu",
    "deixe-me",
    "vou ver",
    "vou verificar",
    "vou olhar",
    "vou dar uma olhada",
    "um momento",
    "um instante",
    "um segundo",
    // Russian
    "посмотрю",
    "проверю",
    "сейчас посмотрю",
    "сейчас проверю",
    "минуту",
    "минутку",
    "секунду",
    "одну минуту",
    "одну секунду",
];

/// The same in languages without spaces between words or with the verb at the end, so these also
/// count at the end of a part.
const ANNOUNCING_IN_SYLLABLES: &[&str] = &[
    // Chinese
    "让我看",
    "让我查",
    "让我确认",
    "我看看",
    "我看一下",
    "我查一下",
    "我来看看",
    "我来看一下",
    "我来查一下",
    "我去看看",
    "我去看一下",
    "我先看看",
    "我先看一下",
    "我先查一下",
    "稍等",
    "稍等一下",
    "请稍等",
    "请稍候",
    // Japanese
    "確認します",
    "確認してみます",
    "見てみます",
    "調べます",
    "調べてみます",
    "少々お待ちください",
    "少しお待ちください",
    // Korean
    "확인하겠습니다",
    "확인해 볼게요",
    "확인해볼게요",
    "확인할게요",
    "살펴보겠습니다",
    "살펴볼게요",
    "찾아볼게요",
    "잠시만",
    "잠깐만",
];

/// Whether the agent only said that it is going to look: "Okay, ich schaue nach."
pub(super) fn is_announcement(said: &str) -> bool {
    let said = said.to_lowercase().replace('’', "'");
    let announces = |part: &str| {
        let part = part.trim();
        ANNOUNCING.iter().any(|start| {
            let rest = part.strip_prefix(start);
            rest.is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
        }) || ANNOUNCING_IN_SYLLABLES
            .iter()
            .any(|words| part.starts_with(words) || part.ends_with(words))
    };
    said.chars().count() <= LONGEST_ANNOUNCEMENT
        && !said.contains(['?', '？'])
        && said
            .split(['.', ',', '!', ':', ';', '…', '。', '，', '、', '！', '：'])
            .any(announces)
}

#[cfg(test)]
mod tests {
    use super::is_announcement;

    #[test]
    fn announcements_are_told_from_answers_in_every_language() {
        for (announcement, answer) in [
            ("Okay, ich schaue nach.", "Ich sehe zwei Chats."),
            ("Let me look.", "All checks passed."),
            ("Je regarde.", "Deux discussions travaillent."),
            ("Vale, déjame mirar.", "Los tests están en verde."),
            ("Fammi controllare.", "Controllo completato, tutto bene."),
            ("Vou verificar.", "Os testes passaram."),
            ("Сейчас посмотрю.", "Работают два чата."),
            ("好的，我看一下。", "我看到两个聊天在运行。"),
            ("让我看看。", "测试都通过了。"),
            ("プロジェクトの状況を確認します。", "テストを確認しました。"),
            ("네, 확인해 볼게요.", "채팅 두 개가 작업 중입니다."),
        ] {
            assert!(is_announcement(announcement), "{announcement}");
            assert!(!is_announcement(answer), "{answer}");
        }
    }
}
