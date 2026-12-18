use ::spellbook::{Dictionary, MAX_WORD_LEN};
use std::collections::HashSet;
use std::path::Path;

/// Spellbook, a pure-Rust spell checker that reads Hunspell dictionaries.
#[derive(Debug)]
pub(super) struct Engine {
    // Boxed so `Checker` stays small: a `Dictionary` is several hundred bytes.
    dictionary: Box<Dictionary>,
    /// Every word added and not removed since, each accepted exactly as written. That also
    /// covers words the dictionary would still reject: forbidden ones (`FORBIDDENWORD`, or
    /// removed earlier) and ones `ICONV` changes before lookup (a curly apostrophe).
    added: HashSet<String>,
}

impl Engine {
    pub(super) fn new(aff: &Path, dic: &Path) -> Result<Self, String> {
        let read =
            |path: &Path| std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()));
        let (aff, dic) = decode(aff, read(aff)?, dic, read(dic)?)?;
        let dictionary = Dictionary::new(&aff, &dic).map_err(|e| e.to_string())?;
        Ok(Engine {
            dictionary: Box::new(dictionary),
            added: HashSet::new(),
        })
    }

    pub(super) fn spell(&self, word: &str) -> bool {
        self.dictionary.check(word) || self.added.contains(word)
    }

    pub(super) fn suggest(&self, word: &str, max: usize) -> Vec<String> {
        let mut out = Vec::new();
        self.dictionary.suggest(word, &mut out);
        out.truncate(max);
        out
    }

    /// Like Hunspell's `add`, every word becomes a stem of its own, even one the dictionary
    /// already accepts, so removing another stem later doesn't take it away. The dictionary
    /// gives its other case forms (`Zorble` for `zorble`); `added` accepts the word itself.
    ///
    /// Spellbook reads `word` as a `.dic` line, so `/` (which starts flags) is escaped.
    /// A tab or a morphological field would end the word early, and no checked token
    /// has whitespace, so words with whitespace are skipped. So are empty words, words over
    /// `MAX_WORD_LEN` (Spellbook never accepts them, and panics adding very long ones) and
    /// words already added.
    pub(super) fn add(&mut self, word: &str) {
        if word.is_empty()
            || word.len() > MAX_WORD_LEN
            || word.contains(char::is_whitespace)
            || !self.added.insert(word.to_owned())
        {
            return;
        }
        // Without flags this can't fail.
        let _ = self.dictionary.add(&word.replace('/', "\\/"));
    }

    pub(super) fn remove(&mut self, word: &str) {
        self.dictionary.remove_stem(word);
        self.added.remove(word);
    }
}

const BOM: &[u8] = b"\xEF\xBB\xBF";

/// Decode an `.aff` / `.dic` pair from the encoding the `.aff`'s `SET` names, as Hunspell
/// reads them. Spellbook only takes UTF-8 text. The paths are only for errors.
fn decode(
    aff_path: &Path,
    aff: Vec<u8>,
    dic_path: &Path,
    dic: Vec<u8>,
) -> Result<(String, String), String> {
    let utf8 = match set_encoding(&aff) {
        // Names match loosely, as Hunspell's 8-bit ones do (`ISO-8859-1`, `iso88591`).
        Some(set) => match set
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase()
            .as_str()
        {
            "utf8" => true,
            "iso88591" => false,
            _ => return Err(format!("unsupported dictionary encoding: {set}")),
        },
        // No `SET`: Hunspell assumes ISO8859-1 but compares bytes, so UTF-8 works with it too.
        None => std::str::from_utf8(&aff).is_ok() && std::str::from_utf8(&dic).is_ok(),
    };
    if utf8 {
        Ok((from_utf8(aff_path, aff)?, from_utf8(dic_path, dic)?))
    } else {
        // Flags are parsed from the decoded text, where a byte from 0x80 up is two bytes, and
        // Spellbook reads one-byte flags byte by byte: such flags can collide. No common
        // ISO8859-1 dictionary uses them.
        Ok((from_latin1(&aff), from_latin1(&dic)))
    }
}

/// The encoding on the `.aff`'s `SET` line, if it has one.
fn set_encoding(aff: &[u8]) -> Option<String> {
    let aff = aff.strip_prefix(BOM).unwrap_or(aff);
    aff.split(|&b| b == b'\n').find_map(|line| {
        let mut words = line
            .split(u8::is_ascii_whitespace)
            .filter(|w| !w.is_empty());
        if words.next()? != b"SET" {
            return None;
        }
        Some(String::from_utf8_lossy(words.next().unwrap_or_default()).into_owned())
    })
}

fn from_utf8(path: &Path, mut bytes: Vec<u8>) -> Result<String, String> {
    if bytes.starts_with(BOM) {
        bytes.drain(..BOM.len());
    }
    String::from_utf8(bytes).map_err(|e| format!("{} is not valid UTF-8: {e}", path.display()))
}

/// ISO8859-1 bytes are the first 256 code points.
fn from_latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const AFF: &str = "SFX S Y 1\nSFX S 0 s .\n";
    const DIC: &str = "2\ncafé/S\nnaïve\n";

    fn decoded(aff: Vec<u8>, dic: Vec<u8>) -> Result<(String, String), String> {
        decode(Path::new("test.aff"), aff, Path::new("test.dic"), dic)
    }

    fn dictionary(aff: Vec<u8>, dic: Vec<u8>) -> Dictionary {
        let (aff, dic) = decoded(aff, dic).unwrap();
        Dictionary::new(&aff, &dic).unwrap()
    }

    fn engine(aff: &str, dic: &str) -> Engine {
        Engine {
            dictionary: Box::new(dictionary(aff.into(), dic.into())),
            added: HashSet::new(),
        }
    }

    #[test]
    fn decode_utf8() {
        let aff = format!("SET UTF-8\n{AFF}").into_bytes();
        let dict = dictionary(aff, DIC.into());
        assert!(dict.check("café"));
        assert!(dict.check("cafés"));
        assert!(dict.check("naïve"));
        assert!(!dict.check("cafe"));
    }

    #[test]
    fn decode_utf8_bom() {
        let aff = [BOM, b"# comment\nSET UTF-8\n", AFF.as_bytes()].concat();
        let dic = [BOM, DIC.as_bytes()].concat();
        let (aff, dic) = decoded(aff, dic).unwrap();
        assert!(aff.starts_with("# comment"));
        assert!(dic.starts_with("2\n"));
        let dict = Dictionary::new(&aff, &dic).unwrap();
        assert!(dict.check("café"));

        // `SET` straight after the BOM counts too, so this isn't read as ISO8859-1.
        let aff = [BOM, b"SET UTF-8\n", AFF.as_bytes()].concat();
        assert_eq!(set_encoding(&aff).as_deref(), Some("UTF-8"));
        assert!(decoded(aff, b"1\ncaf\xe9\n".to_vec()).is_err());
    }

    #[test]
    fn decode_latin1() {
        let aff = format!("SET ISO8859-1\n{AFF}").into_bytes();
        let dic = b"2\ncaf\xe9/S\nna\xefve\n".to_vec();
        let dict = dictionary(aff, dic);
        assert!(dict.check("café"));
        assert!(dict.check("cafés"));
        assert!(dict.check("naïve"));
    }

    #[test]
    fn decode_without_set() {
        let dict = dictionary(AFF.into(), DIC.into());
        assert!(dict.check("café"));
        let dict = dictionary(AFF.into(), b"1\ncaf\xe9\n".to_vec());
        assert!(dict.check("café"));
    }

    #[test]
    fn decode_unsupported() {
        let aff = format!("SET ISO8859-2\n{AFF}").into_bytes();
        let err = decoded(aff, DIC.into()).unwrap_err();
        assert!(err.contains("ISO8859-2"), "{err}");
    }

    #[test]
    fn decode_invalid_utf8() {
        let aff = format!("SET UTF-8\n{AFF}").into_bytes();
        let err = decoded(aff, b"1\ncaf\xe9\n".to_vec()).unwrap_err();
        assert!(err.contains("test.dic"), "{err}");
        let aff = [b"SET UTF-8\n# caf\xe9\n", AFF.as_bytes()].concat();
        let err = decoded(aff, DIC.into()).unwrap_err();
        assert!(err.contains("test.aff"), "{err}");
    }

    #[test]
    fn add_with_slash() {
        let mut engine = engine(AFF, DIC);
        engine.add("and/or");
        assert!(engine.spell("and/or"));
        assert!(!engine.spell("and"));
        // `S` is a flag in this dictionary: it must stay part of the word.
        engine.add("tea/S");
        assert!(engine.spell("tea/S"));
        assert!(!engine.spell("tea"));
        assert!(!engine.spell("teas"));
    }

    #[test]
    fn add_with_whitespace() {
        let mut engine = engine(AFF, DIC);
        engine.add("tea\tcup");
        engine.add("tea po:noun");
        assert!(!engine.spell("tea"));
    }

    #[test]
    fn add_long_word() {
        let mut engine = engine(AFF, DIC);
        // Spellbook panics adding a word over 65,535 bytes.
        let word = "a".repeat(65_536);
        engine.add(&word);
        assert!(!engine.spell(&word));
        let word = "a".repeat(MAX_WORD_LEN);
        engine.add(&word);
        assert!(engine.spell(&word));
    }

    #[test]
    fn add_accepted_word() {
        let mut engine = engine(AFF, DIC);
        engine.add("tea");
        // The dictionary gives a word's case forms.
        assert!(engine.spell("Tea"));
        assert!(engine.spell("TEA"));
        // Words already accepted are still added, as Hunspell adds them, so removing the
        // stem they come from leaves them accepted.
        engine.add("Tea");
        engine.add("cafés");
        engine.remove("tea");
        engine.remove("café");
        assert!(!engine.spell("tea"));
        assert!(engine.spell("Tea"));
        assert!(!engine.spell("café"));
        assert!(engine.spell("cafés"));
    }

    #[test]
    fn add_forbidden_word() {
        let aff = format!("FORBIDDENWORD !\n{AFF}");
        let mut engine = engine(&aff, "2\ncafé/S\nwrod/!\n");
        assert!(!engine.spell("wrod"));
        engine.add("wrod");
        assert!(engine.spell("wrod"));
        engine.remove("wrod");
        assert!(!engine.spell("wrod"));
        engine.add("wrod");
        assert!(engine.spell("wrod"));
    }

    #[test]
    fn add_after_remove() {
        let mut engine = engine(AFF, DIC);
        engine.add("tea");
        assert!(engine.spell("tea"));
        engine.remove("tea");
        assert!(!engine.spell("tea"));
        engine.add("tea");
        assert!(engine.spell("tea"));

        // A word from the dictionary.
        engine.remove("café");
        assert!(!engine.spell("café"));
        assert!(!engine.spell("cafés"));
        engine.add("café");
        assert!(engine.spell("café"));
    }
}
