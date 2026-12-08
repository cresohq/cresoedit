//! Phonemes → model input ids, as Piper builds them.

use std::collections::HashMap;

use crate::download::SpeechError;

const PAD: &str = "_";
const BOS: &str = "^";
const EOS: &str = "$";

/// A voice's `phoneme_id_map`, including multi-codepoint tokens such as `aɪ`.
#[derive(Debug, Clone)]
pub(crate) struct PhonemeIds {
    map: HashMap<String, Vec<i64>>,
    /// Longest key in codepoints, for greedy longest-match tokenization.
    max_key_chars: usize,
}

impl PhonemeIds {
    /// Reads the map from a parsed voice config.
    pub(crate) fn from_config(config: &serde_json::Value) -> Result<Self, SpeechError> {
        let Some(raw) = config.get("phoneme_id_map").and_then(|v| v.as_object()) else {
            return Err(invalid("missing `phoneme_id_map`"));
        };
        let mut map = HashMap::with_capacity(raw.len());
        for (key, ids) in raw {
            let ids = ids
                .as_array()
                .ok_or_else(|| invalid("phoneme ids must be arrays"))?
                .iter()
                .map(|id| {
                    id.as_i64()
                        .ok_or_else(|| invalid("phoneme ids must be integers"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            map.insert(key.clone(), ids);
        }
        for required in [PAD, BOS, EOS] {
            if !map.contains_key(required) {
                return Err(invalid("`phoneme_id_map` lacks `_`, `^`, or `$`"));
            }
        }
        let max_key_chars = map.keys().map(|k| k.chars().count()).max().unwrap_or(1);
        Ok(Self { map, max_key_chars })
    }

    /// `^ _ p₁ _ p₂ _ … $`: BOS, a pad after it and after every phoneme, then EOS.
    ///
    /// Multi-codepoint keys win over their parts (`aɪ` before `a` + `ɪ`): voices
    /// such as Thorsten were trained with diphthongs as single tokens. Phonemes
    /// the voice does not know are skipped.
    pub(crate) fn encode(&self, phonemes: &str) -> Vec<i64> {
        let chars: Vec<char> = phonemes.chars().collect();
        let mut ids = Vec::with_capacity(chars.len() * 2 + 3);
        self.push(&mut ids, BOS);
        self.push(&mut ids, PAD);
        let mut i = 0;
        let mut key = String::new();
        while i < chars.len() {
            let longest = self.max_key_chars.min(chars.len() - i);
            let matched = (1..=longest).rev().find_map(|len| {
                key.clear();
                key.extend(chars.get(i..i + len).unwrap_or_default());
                self.map.get(&key).map(|token| (len, token))
            });
            match matched {
                Some((len, token)) => {
                    ids.extend_from_slice(token);
                    self.push(&mut ids, PAD);
                    i += len;
                }
                None => i += 1,
            }
        }
        self.push(&mut ids, EOS);
        ids
    }

    fn push(&self, ids: &mut Vec<i64>, key: &str) {
        if let Some(token) = self.map.get(key) {
            ids.extend_from_slice(token);
        }
    }
}

fn invalid(reason: &str) -> SpeechError {
    SpeechError::Synthesize(format!("invalid Piper voice config: {reason}"))
}

#[cfg(test)]
mod tests {
    use super::PhonemeIds;

    fn ids(map: &str) -> Result<PhonemeIds, Box<dyn std::error::Error>> {
        let config: serde_json::Value = serde_json::from_str(&format!(
            r#"{{"phoneme_id_map":{{"_":[0],"^":[1],"$":[2]{map}}}}}"#
        ))?;
        Ok(PhonemeIds::from_config(&config)?)
    }

    #[test]
    fn pads_after_bos_and_every_phoneme() -> Result<(), Box<dyn std::error::Error>> {
        let map = ids(r#","a":[10],"b":[11]"#)?;
        assert_eq!(map.encode("ab"), vec![1, 0, 10, 0, 11, 0, 2]);
        assert_eq!(map.encode(""), vec![1, 0, 2]);
        Ok(())
    }

    #[test]
    fn diphthongs_are_single_tokens() -> Result<(), Box<dyn std::error::Error>> {
        let map = ids(r#","a":[14],"ɪ":[74],"ʊ":[100],"t":[32],"aɪ":[161],"aʊ":[162]"#)?;
        // "datˈaɪ" without the stress mark: d is unknown and skipped.
        assert_eq!(map.encode("taɪ"), vec![1, 0, 32, 0, 161, 0, 2]);
        assert_eq!(map.encode("aʊa"), vec![1, 0, 162, 0, 14, 0, 2]);
        assert_eq!(map.encode("ɪa"), vec![1, 0, 74, 0, 14, 0, 2]);
        Ok(())
    }

    #[test]
    fn unknown_phonemes_are_skipped() -> Result<(), Box<dyn std::error::Error>> {
        let map = ids(r#","a":[10]"#)?;
        assert_eq!(map.encode("xay"), vec![1, 0, 10, 0, 2]);
        Ok(())
    }

    #[test]
    fn decomposed_cedilla_maps_to_two_tokens() -> Result<(), Box<dyn std::error::Error>> {
        let map = ids(r#","c":[16],"̧":[140],"ç":[40]"#)?;
        assert_eq!(map.encode("c\u{327}"), vec![1, 0, 16, 0, 140, 0, 2]);
        Ok(())
    }

    #[test]
    fn rejects_maps_without_special_tokens() -> Result<(), Box<dyn std::error::Error>> {
        let config: serde_json::Value = serde_json::from_str(r#"{"phoneme_id_map":{"a":[1]}}"#)?;
        assert!(PhonemeIds::from_config(&config).is_err());
        assert!(PhonemeIds::from_config(&serde_json::json!({})).is_err());
        Ok(())
    }
}
