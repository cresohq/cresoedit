//! Tells the languages of the voice apart in a written reply, because the voice reads better when
//! it knows.

use crate::phrases::Language;
use crate::script::{is_han, is_hangul, is_kana};

/// Frequent words of the languages with spaces between words. One that several of them have is in the
/// list of each, so it does not decide.
const FREQUENT: &[(Option<Language>, &[&str])] = &[
    (
        Some(Language::German),
        &[
            "der", "das", "und", "ist", "nicht", "ich", "ein", "eine", "einen", "mit", "auf",
            "für", "den", "dem", "zu", "von", "im", "wird", "werden", "sind", "auch", "wenn",
            "oder", "noch", "kein", "keine", "habe", "jetzt", "sich", "wie", "nur", "aber", "beim",
            "zum", "zur", "du", "wir",
        ],
    ),
    (
        Some(Language::English),
        &[
            "the", "and", "is", "not", "of", "to", "a", "it", "for", "with", "that", "this", "are",
            "be", "have", "has", "you", "i", "we", "from", "by", "as", "or", "but", "if", "when",
            "your", "can", "which", "there", "now", "they", "does",
        ],
    ),
    (
        Some(Language::French),
        &[
            "le",
            "la",
            "les",
            "l",
            "de",
            "des",
            "du",
            "un",
            "une",
            "et",
            "est",
            "sont",
            "à",
            "a",
            "au",
            "aux",
            "en",
            "que",
            "qui",
            "dans",
            "pour",
            "sur",
            "avec",
            "ce",
            "cette",
            "ces",
            "il",
            "elle",
            "je",
            "j",
            "vous",
            "nous",
            "ne",
            "pas",
            "mais",
            "ou",
            "où",
            "été",
            "être",
            "se",
            "si",
            "votre",
            "maintenant",
            "tous",
            "aussi",
            "non",
        ],
    ),
    (
        Some(Language::Spanish),
        &[
            "el", "la", "los", "las", "de", "del", "que", "y", "en", "un", "una", "a", "al", "es",
            "no", "se", "con", "por", "para", "su", "sus", "lo", "como", "más", "pero", "está",
            "están", "ha", "han", "he", "este", "esta", "esto", "si", "sin", "ya", "también", "o",
            "hay", "cuando", "ahora", "todos", "todas",
        ],
    ),
    (
        Some(Language::Italian),
        &[
            "il", "la", "lo", "gli", "le", "l", "i", "di", "del", "della", "dei", "delle", "dell",
            "che", "e", "è", "un", "una", "a", "al", "alla", "da", "dal", "nel", "nella", "non",
            "si", "con", "ho", "ha", "sono", "come", "più", "ma", "anche", "questo", "questa", "o",
            "se", "ora", "quando", "stato", "tutti", "tutte", "su",
        ],
    ),
    (
        Some(Language::Portuguese),
        &[
            "o", "a", "as", "de", "do", "da", "dos", "que", "e", "é", "em", "um", "uma", "não",
            "no", "na", "nos", "nas", "ao", "à", "se", "por", "para", "como", "mais", "mas",
            "está", "estão", "foi", "são", "este", "esta", "isso", "você", "seu", "sua", "eu",
            "também", "já", "ou", "sem", "quando", "agora", "todos", "todas",
        ],
    ),
    (
        Some(Language::Russian),
        &[
            "и",
            "в",
            "не",
            "на",
            "что",
            "с",
            "по",
            "это",
            "как",
            "для",
            "из",
            "от",
            "или",
            "но",
            "все",
            "всё",
            "уже",
            "если",
            "я",
            "вы",
            "мы",
            "был",
            "была",
            "были",
            "теперь",
            "только",
            "есть",
            "нет",
            "к",
            "у",
            "о",
            "его",
            "при",
            "чтобы",
            "можно",
            "нужно",
        ],
    ),
    // Languages the voice does not speak, so they are not taken for one that it does. Dutch
    (
        None,
        &[
            "de", "het", "een", "en", "is", "van", "niet", "zijn", "voor", "met", "op", "dat",
            "maar", "ook", "naar", "wordt", "nog", "je", "te", "of", "in", "kunt", "heb", "dit",
            "deze", "er", "aan", "nu", "geen", "alle",
        ],
    ),
    // Polish
    (
        None,
        &[
            "nie", "się", "jest", "że", "w", "z", "na", "do", "i", "a", "to", "są", "już", "ale",
            "jak", "dla", "od", "po", "przez", "o", "tylko", "teraz", "ma",
        ],
    ),
    // Czech and Slovak
    (
        None,
        &[
            "je", "se", "sa", "na", "že", "to", "a", "v", "s", "není", "jsou", "sú", "pro", "pre",
            "ale", "do", "už", "si", "jak", "i", "o", "za", "nie", "po", "teď",
        ],
    ),
    // Romanian
    (
        None,
        &[
            "și", "nu", "este", "la", "de", "în", "pe", "cu", "un", "o", "a", "mai", "că", "sunt",
            "pentru", "din", "au", "sau", "care", "dar", "acum", "se", "am", "toate",
        ],
    ),
    // Catalan
    (
        None,
        &[
            "el", "la", "els", "les", "l", "de", "del", "dels", "que", "i", "en", "un", "una", "a",
            "al", "és", "no", "amb", "per", "però", "està", "estan", "ja", "més", "ha", "han",
            "es", "he", "aquest", "aquesta", "o", "totes", "tots", "d",
        ],
    ),
    // Swedish, Danish, and Norwegian
    (
        None,
        &[
            "och", "og", "att", "at", "det", "den", "de", "är", "er", "som", "på", "för", "inte",
            "ikke", "en", "ett", "et", "av", "af", "har", "til", "till", "i", "med", "jeg", "jag",
            "du", "men", "nu", "alla", "alle", "om", "der",
        ],
    ),
    // Turkish
    (
        None,
        &[
            "ve", "bir", "bu", "için", "ile", "da", "de", "değil", "ama", "çok", "daha", "var",
            "yok", "tüm", "olarak", "şimdi", "o", "ne",
        ],
    ),
];

/// Frequent German words that others have as well. They keep a German text from being taken for one
/// of those, but do not make a text German.
const SHARED_GERMAN: &[&str] = &["da", "des", "es", "die"];

/// Letters of languages that look like Russian: Ukrainian, Belarusian, Serbian, and Macedonian.
const NOT_RUSSIAN: &[char] = &[
    'і', 'ї', 'є', 'ґ', 'ў', 'ј', 'љ', 'њ', 'ћ', 'ђ', 'џ', 'ѓ', 'ќ', 'ѕ',
];
/// Letters Russian has but Bulgarian, which shares its frequent words, does not.
const RUSSIAN_ONLY: &[char] = &['ы', 'э', 'ё'];
/// Chinese or Japanese characters, or Korean syllables, that count as one frequent word.
const SYLLABLES_PER_HIT: usize = 4;

/// The language of `text`, or `None` when it cannot be told or is none that the voice speaks.
pub(crate) fn language_of(text: &str) -> Option<Language> {
    let text = text.to_lowercase();
    let count = |list: &[&str]| {
        let words = text.split(|ch: char| !ch.is_alphanumeric());
        words.filter(|word| list.contains(word)).count()
    };
    let mut hits: Vec<(Option<Language>, usize)> = FREQUENT
        .iter()
        .map(|(language, words)| (*language, count(words)))
        .collect();
    if text.contains(NOT_RUSSIAN) || !text.contains(RUSSIAN_ONLY) {
        hits.retain(|(language, _)| *language != Some(Language::Russian));
    }
    hits.extend(in_syllables(&text).map(|(language, count)| (Some(language), count)));
    let shared = count(SHARED_GERMAN);
    let with_shared = |(language, count): &(Option<Language>, usize)| match language {
        Some(Language::German) => count + shared,
        _ => *count,
    };
    let most = hits
        .iter()
        .map(with_shared)
        .max()
        .filter(|most| *most > 0)?;
    hits.retain(|hit| with_shared(hit) == most);
    if hits.len() > 1 {
        // A short text can have nothing but an "a", which is most likely English here.
        hits.retain(|(language, count)| {
            matches!(language, Some(Language::German | Language::English)) && *count == most
        });
    }
    match hits.as_slice() {
        [(language, own)] if *own > 0 => *language,
        _ => None,
    }
}

/// Which of Chinese, Japanese, and Korean `text` has parts in, and how much they count.
fn in_syllables(text: &str) -> Option<(Language, usize)> {
    let count = |is: fn(char) -> bool| text.chars().filter(|ch| is(*ch)).count();
    let (han, kana, hangul) = (count(is_han), count(is_kana), count(is_hangul));
    let (language, syllables) = if hangul > han + kana {
        (Language::Korean, hangul)
    } else if kana > 0 && kana * 4 >= han {
        // Chinese at most quotes a few of them.
        (Language::Japanese, han + kana)
    } else {
        (Language::Chinese, han)
    };
    let is_alone = !text
        .chars()
        .any(|ch| ch.is_alphabetic() && !(is_han(ch) || is_kana(ch) || is_hangul(ch)));
    let hits = if is_alone {
        syllables
    } else {
        syllables / SYLLABLES_PER_HIT
    };
    (hits > 0).then_some((language, hits))
}

#[cfg(test)]
mod tests;
