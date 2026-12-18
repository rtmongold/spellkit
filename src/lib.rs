//! Cross-platform native spell checking: [`NSSpellChecker`] on macOS, [`ISpellChecker`]
//! on Windows, and [`hunspell`] with system dictionaries on other Unix. With the
//! `spellbook` feature, other Unix checks with [Spellbook], a pure-Rust spell checker that
//! reads Hunspell dictionaries, instead of linking the Hunspell library. It still uses the
//! system's dictionaries; the README section "Without the Hunspell library" lists the
//! main differences.
//!
//! Spellkit does not bundle dictionaries or implement its own spelling algorithm.
//! Use it when you want OS dictionaries and a small API; use a crate like Spellbook
//! when you want a portable engine and app-shipped word lists.
//! Behavior can differ across operating systems where the backends differ.
//!
//! # Example
//!
//! ```
//! use spellkit::Checker;
//!
//! let checker = Checker::new().unwrap();
//!
//! let errors: Vec<_> = checker.check("I beleeve I can fly").collect();
//!
//! assert_eq!(errors.len(), 1);
//! assert_eq!(errors[0].text(), "beleeve");
//! ```
//!
//! ```compile_fail
//! fn needs_send<T: Send>() {}
//! needs_send::<spellkit::Checker>();
//! ```
//!
//! [`ISpellChecker`]: https://docs.microsoft.com/en-us/windows/desktop/api/spellcheck/nn-spellcheck-ispellchecker
//! [`NSSpellChecker`]: https://developer.apple.com/documentation/appkit/nsspellchecker
//! [`hunspell`]: https://hunspell.github.io/
//! [Spellbook]: https://github.com/helix-editor/spellbook
use cfg_if::cfg_if;
use std::fmt;
use std::marker::PhantomData;
use std::ops::Range;
use std::path::PathBuf;

/// Failure creating a [`Checker`].
///
/// Match on this instead of a single “unavailable” flag: Linux can report missing
/// Hunspell files, while macOS and Windows report an unsupported language tag.
///
/// In a UI, treat [`Error::DictionaryNotFound`], [`Error::UnsupportedLocale`], and
/// [`Error::InitializationFailed`] as soft-disable (log and leave spellcheck off).
/// Do not abort the process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The locale string was empty or could not be normalized.
    InvalidLocale,
    /// The OS has no spell checker for this language (macOS / Windows).
    ///
    /// Soft-disable spellcheck for this locale; do not crash the app.
    UnsupportedLocale { locale: String },
    /// No Hunspell `.aff` / `.dic` pair was found (Linux / other Unix).
    ///
    /// `searched` is the directory list that was walked (`DICPATH`, XDG
    /// hunspell dirs, system paths, then Flatpak `/app/share/hunspell`).
    /// Soft-disable spellcheck; do not crash the app.
    DictionaryNotFound {
        locale: String,
        searched: Vec<PathBuf>,
    },
    /// The backend started but failed (null Hunspell handle, COM factory, empty
    /// macOS system language). With the `spellbook` feature, also a dictionary that
    /// isn't UTF-8 or ISO8859-1, or that Spellbook can't parse. Soft-disable
    /// spellcheck; do not crash the app.
    InitializationFailed {
        locale: Option<String>,
        message: String,
    },
    /// Filesystem or backend I/O failed (Linux personal wordlist, Windows Remove QI/Add).
    Io { message: String },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidLocale => write!(f, "invalid locale"),
            Error::UnsupportedLocale { locale } => write!(f, "unsupported locale: {locale}"),
            Error::DictionaryNotFound { locale, searched } => write!(
                f,
                "dictionary not found for locale: {locale}, searched: {searched:?}"
            ),
            Error::InitializationFailed { locale, message } => write!(
                f,
                "initialization failed for locale: {locale:?}, message: {message}"
            ),
            Error::Io { message } => write!(f, "io error: {message}"),
        }
    }
}

impl std::error::Error for Error {}

pub(crate) fn strip_posix_locale(locale: &str) -> &str {
    locale.trim().split(['.', '@']).next().unwrap_or("").trim()
}

fn case_subtag(index: usize, part: &str) -> String {
    if index == 0 {
        return part.to_ascii_lowercase();
    }
    let alpha = part.chars().all(|c| c.is_ascii_alphabetic());
    let digit = part.chars().all(|c| c.is_ascii_digit());
    if alpha && part.len() == 4 {
        let mut chars = part.chars();
        let Some(first) = chars.next() else {
            return String::new();
        };
        let mut out = String::new();
        out.push(first.to_ascii_uppercase());
        out.extend(chars.map(|c| c.to_ascii_lowercase()));
        return out;
    }
    if (alpha && part.len() == 2) || (digit && part.len() == 3) {
        return part.to_ascii_uppercase();
    }
    part.to_owned()
}

pub(crate) fn normalize_locale(locale: &str) -> (String, String) {
    let parts: Vec<String> = strip_posix_locale(locale)
        .split(['_', '-'])
        .filter(|s| !s.is_empty())
        .enumerate()
        .map(|(i, part)| case_subtag(i, part))
        .collect();
    (parts.join("_"), parts.join("-"))
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn lookup_candidates<'a>(raw: &'a str, hunspell: &'a str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut push = |s: &'a str| {
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    };
    push(raw);
    push(hunspell);
    if hunspell == "en" {
        push("en_US");
        push("en_GB");
    }
    out
}

#[cfg(any(all(unix, not(target_os = "macos")), test))]
pub(crate) fn locale_from_vars(get: impl Fn(&str) -> Option<String>) -> Option<String> {
    for key in ["LC_ALL", "LC_CTYPE", "LANG"] {
        let Some(val) = get(key) else {
            continue;
        };
        let base = strip_posix_locale(&val);
        if base.is_empty() || base == "C" || base == "POSIX" {
            continue;
        }
        return Some(base.to_owned());
    }
    None
}

cfg_if! {
    if #[cfg(target_os = "macos")] {
        mod mac;
        use crate::mac as imp;
    } else if #[cfg(windows)] {
        mod win;
        use crate::win as imp;
    } else if #[cfg(unix)] {
        mod unix;
        use crate::unix as imp;
    } else {
        compile_error!("target platform is not supported");
    }
}

/// Instance of the system spell checker.
///
/// `Checker` is not `Send` or `Sync`. Create and use it on one thread only
/// (typically the UI thread). Keep one instance per locale on that thread;
/// recreate when the locale changes. See the crate README sections
/// "Threading" and "Integrating in a UI", and `examples/ui_integration.rs`.
///
/// macOS also serializes access to the shared `NSSpellChecker`.
#[derive(Debug)]
pub struct Checker(imp::Checker, PhantomData<*const ()>);

impl Checker {
    /// Create a checker with a platform default locale.
    ///
    /// - **Linux:** `LC_ALL` / `LC_CTYPE` / `LANG` if a Hunspell dictionary exists,
    ///   otherwise `en_US` / `en_GB` / `en`.
    /// - **macOS:** the system default language
    /// - **Windows:** the user locale if the OS has a checker, otherwise `en-US`
    pub fn new() -> Result<Self, Error> {
        Ok(Checker(imp::Checker::new()?, PhantomData))
    }

    /// Create a checker for a specific locale (`en_US` or `en-US` both work).
    ///
    /// A POSIX encoding or `@modifier` is stripped first. On Linux the raw stem
    /// is tried before the normalized name (so `en_US-large` works), and a bare
    /// `en` falls back to `en_US` then `en_GB`.
    ///
    /// - empty string → [`Error::InvalidLocale`]
    /// - **Linux:** missing `.aff` / `.dic` → [`Error::DictionaryNotFound`]
    /// - **macOS / Windows:** language not installed → [`Error::UnsupportedLocale`]
    pub fn with_locale(locale: &str) -> Result<Self, Error> {
        let raw = strip_posix_locale(locale);
        if raw.is_empty() {
            return Err(Error::InvalidLocale);
        }
        let (hunspell, bcp47) = normalize_locale(raw);
        if hunspell.is_empty() {
            return Err(Error::InvalidLocale);
        }
        Ok(Checker(
            imp::Checker::with_locale(raw, &hunspell, &bcp47)?,
            PhantomData,
        ))
    }

    /// Spelling suggestions for `word`.
    ///
    /// Returns at most 10 suggestions, or an empty list if none are available
    /// (including empty `word`). Ranking order is backend-defined and is not
    /// guaranteed to match across platforms.
    ///
    /// Pass a single token, usually [`SpellingError::text`] from [`Checker::check`].
    /// Multi-word strings are not a supported input.
    pub fn suggest(&self, word: &str) -> Vec<String> {
        self.0.suggest(word)
    }

    /// Check `text` for spelling errors.
    ///
    /// Ranges are UTF-8 byte offsets into the same `text` you passed in. Linux
    /// tokenizes with Hunspell `WORDCHARS` / `ICONV` from the dictionary `.aff`,
    /// skips URLs and emails, and trims leading/trailing quote-like word
    /// characters. macOS and Windows use the OS APIs (those platforms do **not**
    /// promise the Linux URL/email skips).
    ///
    /// # Guarantees
    ///
    /// - `start` / `end` are UTF-8 char boundaries of `text`.
    /// - `&text[err.start()..err.end()] == err.text()` and
    ///   `&text[err.range()] == err.text()`.
    /// - Empty `text` yields an empty iterator.
    pub fn check<'a>(
        &'a self,
        text: &'a str,
    ) -> impl Iterator<Item = SpellingError> + 'a + use<'a> {
        self.0.check(text).map(SpellingError)
    }

    /// Returns true if `word` is a single spelled-correctly token.
    ///
    /// The input is trimmed. It must be exactly one whitespace-delimited token
    /// that contains at least one letter or digit. Otherwise this returns
    /// `false` (empty input, `"!!!"`, `"hello world"`, etc.).
    pub fn is_correct(&self, word: &str) -> bool {
        let word = word.trim();
        if word.is_empty() {
            return false;
        }

        let mut tokens = word.split_whitespace();
        let Some(token) = tokens.next() else {
            return false;
        };
        if tokens.next().is_some() {
            return false;
        }
        if !token.chars().any(|c| c.is_alphanumeric()) {
            return false;
        }

        self.check(word).next().is_none()
    }

    /// Ignore `word` for future [`Checker::check`] calls on **this** instance.
    ///
    /// - **Linux:** this Hunspell handle only (with the `spellbook` feature, this
    ///   checker only, and in fewer case forms than Hunspell accepts).
    /// - **macOS:** this document tag only.
    /// - **Windows:** this COM checker only.
    ///
    /// Not persisted across process restarts. Not shared with another
    /// [`Checker`]. For a durable personal dictionary use [`Checker::learn`].
    pub fn ignore(&mut self, word: &str) {
        self.0.ignore(word)
    }

    /// Add `word` to the persistent user dictionary.
    ///
    /// - **macOS:** [`NSSpellChecker::learnWord`] (system learned words).
    /// - **Windows:** [`ISpellChecker::Add`] (`%AppData%\\Microsoft\\Spelling\\...`).
    /// - **Linux:** append to the Spellkit personal wordlist and `Hunspell_add` (with
    ///   the `spellbook` feature, add to Spellbook's dictionary).
    ///
    /// Unlike [`Checker::ignore`], this survives process restart (and on macOS/Windows
    /// may affect other apps using the system checker).
    pub fn learn(&mut self, word: &str) -> Result<(), Error> {
        self.0.learn(word)
    }

    /// Remove `word` from the persistent user dictionary.
    ///
    /// - **macOS:** `unlearnWord`
    /// - **Windows:** `ISpellChecker2::Remove` (fail with [`Error::Io`] if QI fails)
    /// - **Linux:** remove from personal wordlist + `Hunspell_remove` (with the
    ///   `spellbook` feature, Spellbook's `remove_stem`)
    pub fn unlearn(&mut self, word: &str) -> Result<(), Error> {
        self.0.unlearn(word)
    }

    /// Whether `word` is in the persistent user dictionary.
    ///
    /// - **macOS:** `hasLearnedWord`
    /// - **Windows:** best-effort scan of the language's `default.dic` under
    ///   `%AppData%\Microsoft\Spelling\<tag>\` (UTF-16 LE)
    /// - **Linux:** membership in the loaded personal wordlist set
    ///
    /// Returns `false` for empty `word`. Does not mean "spelled correctly" (base
    /// dictionary words can be correct without being learned).
    pub fn has_learned(&self, word: &str) -> bool {
        self.0.has_learned(word)
    }

    /// Language tag this checker is using (Hunspell `en_US` or BCP-47 `en-US`).
    ///
    /// After [`Checker::new`] this is the locale that was actually selected, not
    /// a placeholder for “system default.”
    pub fn locale(&self) -> &str {
        self.0.locale()
    }

    /// Locales the OS can check.
    ///
    /// Linux: Hunspell `*.dic` stems on `DICPATH`, XDG data dirs, system
    /// paths, and `/app/share/hunspell`.
    pub fn available_locales() -> Vec<String> {
        imp::Checker::available_locales()
    }
}

/// A spelling error in a string previously passed to [`Checker::check`].
///
/// `start` / `end` / `range` are UTF-8 char boundaries into that same string.
/// `&text[err.range()]` equals [`SpellingError::text`].
pub struct SpellingError(imp::SpellingError);

impl SpellingError {
    /// Misspelled token (`&text[start()..end()]`).
    pub fn text(&self) -> &str {
        self.0.text()
    }
    /// Inclusive UTF-8 byte start into the original `text` (char boundary).
    pub fn start(&self) -> usize {
        self.0.start()
    }
    /// Exclusive UTF-8 byte end into the original `text` (char boundary).
    pub fn end(&self) -> usize {
        self.0.end()
    }

    /// `start()..end()`.
    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }
}

impl fmt::Display for SpellingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} @ {}..{}", self.text(), self.start(), self.end())
    }
}

#[cfg(test)]
mod tests {
    use super::{Checker, Error, locale_from_vars, normalize_locale};

    #[test]
    fn no_errors() {
        let text = "I'm happy that this sentence has no errors.";
        let checker = Checker::with_locale("en_US").unwrap();
        assert_eq!(checker.check(text).count(), 0);
    }

    #[test]
    fn single_error() {
        let text = "beleeve";
        let checker = Checker::with_locale("en_US").unwrap();
        let errors = checker.check(text).collect::<Vec<_>>();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].text(), "beleeve");
        assert_eq!(&text[errors[0].start()..errors[0].end()], "beleeve");
    }

    #[test]
    fn multiple_errors() {
        let text = "asdf hjkl qwer uiop";
        let checker = Checker::with_locale("en_US").unwrap();
        let errors = checker.check(text).collect::<Vec<_>>();
        assert_eq!(errors.len(), 4);
        assert_eq!(errors[0].text(), "asdf");
        assert_eq!(errors[1].text(), "hjkl");
        assert_eq!(errors[2].text(), "qwer");
        assert_eq!(errors[3].text(), "uiop");
    }

    #[test]
    fn error_ranges() {
        let text = "one asdf two";
        let checker = Checker::with_locale("en_US").unwrap();
        let errors: Vec<_> = checker.check(text).collect();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].text(), "asdf");
        assert_eq!(errors[0].start(), 4);
        assert_eq!(errors[0].end(), 8);
        assert_eq!(&text[errors[0].start()..errors[0].end()], "asdf");
    }

    #[test]
    fn empty() {
        let checker = Checker::with_locale("en_US").unwrap();
        assert_eq!(checker.check("").count(), 0);
    }

    #[test]
    fn ignore() {
        let mut checker = Checker::with_locale("en_US").unwrap();
        assert_eq!(checker.check("foobarbaz").count(), 1);
        checker.ignore("foobarbaz");
        assert_eq!(checker.check("foobarbaz").count(), 0);
    }

    #[test]
    fn ignore_not_permanent() {
        let mut checker = Checker::with_locale("en_US").unwrap();
        checker.ignore("foobarbaz");
        drop(checker);
        let checker = Checker::with_locale("en_US").unwrap();
        assert_eq!(checker.check("foobarbaz").count(), 1);
    }

    #[test]
    fn with_locale_en_us() {
        assert!(Checker::with_locale("en_US").is_ok());
        assert!(Checker::with_locale("en-US").is_ok());
    }

    #[test]
    fn with_locale_empty() {
        assert!(matches!(
            Checker::with_locale(""),
            Err(Error::InvalidLocale)
        ));
    }

    #[test]
    fn normalize_locale_tags() {
        assert_eq!(
            normalize_locale("en_US.UTF-8"),
            ("en_US".into(), "en-US".into())
        );
        assert_eq!(
            normalize_locale("en_US.UTF-8@euro"),
            ("en_US".into(), "en-US".into())
        );
        assert_eq!(normalize_locale("en-us"), ("en_US".into(), "en-US".into()));
        assert_eq!(
            normalize_locale("zh-Hans-CN"),
            ("zh_Hans_CN".into(), "zh-Hans-CN".into())
        );
        assert_eq!(
            normalize_locale("zh_hans_cn"),
            ("zh_Hans_CN".into(), "zh-Hans-CN".into())
        );
        assert_eq!(
            normalize_locale("sr-Latn-RS"),
            ("sr_Latn_RS".into(), "sr-Latn-RS".into())
        );
        assert_eq!(
            normalize_locale("es-419"),
            ("es_419".into(), "es-419".into())
        );
        assert_eq!(
            normalize_locale("en_US-large"),
            ("en_US_large".into(), "en-US-large".into())
        );
    }

    #[test]
    fn locale_from_vars_order() {
        let get = |key: &str| match key {
            "LC_MESSAGES" => Some("fr_FR".into()),
            "LC_CTYPE" => Some("de_DE.UTF-8".into()),
            "LANG" => Some("en_US".into()),
            _ => None,
        };
        assert_eq!(locale_from_vars(get).as_deref(), Some("de_DE"));

        let get = |key: &str| match key {
            "LC_ALL" => Some("C".into()),
            "LANG" => Some("en_GB.UTF-8".into()),
            _ => None,
        };
        assert_eq!(locale_from_vars(get).as_deref(), Some("en_GB"));
    }

    #[test]
    fn with_locale_encoding_only() {
        assert!(matches!(
            Checker::with_locale(".UTF-8"),
            Err(Error::InvalidLocale)
        ));
        assert!(matches!(
            Checker::with_locale("@euro"),
            Err(Error::InvalidLocale)
        ));
    }

    #[test]
    #[cfg(all(unix, not(target_os = "macos")))]
    fn with_locale_raw_stem_and_bare_en() {
        assert!(Checker::with_locale("en_US.UTF-8").is_ok());
        assert!(Checker::with_locale("en-us").is_ok());
        let checker = Checker::with_locale("en").unwrap();
        assert!(matches!(checker.locale(), "en" | "en_US" | "en_GB"));
        if std::path::Path::new("/usr/share/hunspell/en_US-large.aff").is_file()
            && std::path::Path::new("/usr/share/hunspell/en_US-large.dic").is_file()
        {
            let checker = Checker::with_locale("en_US-large").unwrap();
            assert_eq!(checker.locale(), "en_US-large");
        }
    }

    #[test]
    #[cfg(all(unix, not(target_os = "macos")))]
    fn with_locale_unknown() {
        match Checker::with_locale("zz_ZZ") {
            Err(Error::DictionaryNotFound { locale, searched }) => {
                assert!(locale.contains("zz"));
                assert!(!searched.is_empty());
            }
            other => panic!("expected DictionaryNotFound, got {other:?}"),
        }
    }

    #[test]
    #[cfg(any(windows, target_os = "macos"))]
    fn with_locale_unknown() {
        match Checker::with_locale("zz_ZZ") {
            Err(Error::UnsupportedLocale { locale }) => {
                assert!(locale.to_lowercase().contains("zz"));
            }
            other => panic!("expected UnsupportedLocale, got {other:?}"),
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn unix_locale_or_skip(locales: &[&str]) -> Option<Checker> {
        for tag in locales {
            match Checker::with_locale(tag) {
                Ok(c) => return Some(c),
                Err(Error::DictionaryNotFound { .. }) => continue,
                Err(e) => panic!("{e}"),
            }
        }
        if std::env::var_os("CI").is_some() {
            panic!("missing Hunspell dicts for {locales:?} (CI must install them)");
        }
        None
    }

    #[test]
    #[cfg(all(unix, not(target_os = "macos")))]
    fn hunspell_de_de() {
        let Some(checker) = unix_locale_or_skip(&["de_DE", "de"]) else {
            return;
        };
        assert!(checker.is_correct("Haus"));
        assert!(!checker.is_correct("Hauzz"));
        assert!(!checker.suggest("Hauzz").is_empty());
    }

    #[test]
    #[cfg(all(unix, not(target_os = "macos")))]
    fn hunspell_fr() {
        let Some(checker) = unix_locale_or_skip(&["fr_FR", "fr"]) else {
            return;
        };
        assert!(checker.is_correct("bonjour"));
        assert!(!checker.is_correct("bonjoour"));
        assert!(!checker.suggest("bonjoour").is_empty());
    }

    // Only with Spellbook: the Hunspell backend passes UTF-8 words to this ISO8859-1 dictionary.
    #[test]
    #[cfg(all(unix, not(target_os = "macos"), feature = "spellbook"))]
    fn hunspell_de_at_frami() {
        let Some(checker) = unix_locale_or_skip(&["de_AT_frami"]) else {
            return;
        };
        assert!(checker.is_correct("Mädchen"));
        assert!(!checker.is_correct("Mädchenn"));
        assert!(checker.suggest("Mädchn").iter().any(|s| s == "Mädchen"));
    }

    #[test]
    fn utf8_range() {
        let text = "café beleeve";
        let checker = Checker::with_locale("en_US").unwrap();
        let errors: Vec<_> = checker.check(text).collect();
        let e = errors
            .iter()
            .find(|e| e.text() == "beleeve")
            .unwrap_or_else(|| {
                panic!(
                    "expected beleeve, got {:?}",
                    errors.iter().map(|e| e.text()).collect::<Vec<_>>()
                )
            });
        assert_eq!(&text[e.start()..e.end()], "beleeve");
        assert_eq!(e.range(), e.start()..e.end());
        assert!(e.start() > 0);
    }

    #[test]
    fn utf8_range_astral_prefix() {
        let text = "🙂 beleeve";
        let checker = Checker::with_locale("en_US").unwrap();
        let errors: Vec<_> = checker.check(text).collect();
        let e = errors
            .iter()
            .find(|e| e.text() == "beleeve")
            .unwrap_or_else(|| {
                panic!(
                    "expected beleeve, got {:?}",
                    errors.iter().map(|e| e.text()).collect::<Vec<_>>()
                )
            });
        assert_eq!(&text[e.start()..e.end()], "beleeve");
        assert!(text.is_char_boundary(e.start()));
        assert!(text.is_char_boundary(e.end()));
        assert_eq!(e.range(), e.start()..e.end());
    }

    #[test]
    fn locale_en() {
        let checker = Checker::with_locale("en_US").unwrap();
        assert!(checker.locale().to_lowercase().contains("en"));
    }

    #[test]
    fn available_locales_nonempty() {
        assert!(!Checker::available_locales().is_empty());
    }

    #[test]
    fn suggest_misspelling() {
        let checker = Checker::with_locale("en_US").unwrap();
        let suggestions = checker.suggest("beleeve");
        assert!(!suggestions.is_empty());
    }

    #[test]
    fn is_correct() {
        let checker = Checker::with_locale("en_US").unwrap();
        assert!(checker.is_correct("believe"));
        assert!(!checker.is_correct("beleeve"));
        assert!(!checker.is_correct(""));
        assert!(!checker.is_correct("   "));
        assert!(!checker.is_correct("!!!"));
        assert!(!checker.is_correct("hello world"));
        assert!(checker.is_correct("  believe  "));
    }

    #[test]
    fn ignore_interior_nul() {
        let mut checker = Checker::with_locale("en_US").unwrap();
        checker.ignore("foo\0bar");
    }

    #[test]
    #[cfg(all(unix, not(target_os = "macos")))]
    fn ignore_slash_is_not_flags() {
        let mut checker = Checker::with_locale("en_US").unwrap();
        // `G` is en_US's `-ing` suffix flag in a `.dic` line.
        checker.ignore("spellkitslashxyz/G");
        assert_eq!(checker.check("spellkitslashxyz").count(), 1);
        assert_eq!(checker.check("spellkitslashxyzing").count(), 1);
    }

    #[test]
    #[cfg(all(unix, not(target_os = "macos")))]
    fn ignore_long_word() {
        let mut checker = Checker::with_locale("en_US").unwrap();
        // Spellbook panics adding a word over 65,535 bytes.
        checker.ignore(&"a".repeat(65_536));
    }

    #[test]
    fn new_succeeds() {
        assert!(Checker::with_locale("en_US").is_ok());
    }

    #[test]
    #[cfg(all(unix, not(target_os = "macos")))]
    fn curly_apostrophe_is_one_word() {
        let checker = Checker::with_locale("en_US").unwrap();
        // U+2019 RIGHT SINGLE QUOTATION MARK between n and t
        assert_eq!(checker.check("don\u{2019}t").count(), 0);
        assert_eq!(checker.check("don't").count(), 0);
    }

    #[test]
    #[cfg(all(unix, not(target_os = "macos")))]
    fn quoted_word_strips_quotes() {
        let checker = Checker::with_locale("en_US").unwrap();
        assert_eq!(checker.check("'hello'").count(), 0);
    }

    #[test]
    #[cfg(all(unix, not(target_os = "macos")))]
    fn skips_url_and_email() {
        let checker = Checker::with_locale("en_US").unwrap();
        assert_eq!(
            checker
                .check("see https://example.com/foo and a@b.co please")
                .count(),
            0
        );
    }

    /// Held by tests that write the personal wordlist (one per locale): `unlearn` rewrites it
    /// from its checker's learned words, dropping any that another test learned meanwhile.
    static WORDLIST: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn learn_then_has_learned() {
        let _wordlist = WORDLIST.lock().unwrap_or_else(|e| e.into_inner());
        let mut checker = Checker::with_locale("en_US").unwrap();
        let word = "spellkitlearnwordxyz";
        let _ = checker.unlearn(word);
        assert!(!checker.has_learned(word));
        checker.learn(word).unwrap();
        assert!(checker.has_learned(word));

        // Windows: Add may not affect Check on the same instance; recreate.
        let locale = checker.locale().to_owned();
        drop(checker);
        let mut checker = Checker::with_locale(&locale).unwrap();
        assert!(checker.has_learned(word));
        assert_eq!(checker.check(word).count(), 0);

        checker.unlearn(word).unwrap();
        assert!(!checker.has_learned(word));

        // Unlearning takes effect at once, and learning again undoes it.
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            assert_eq!(checker.check(word).count(), 1);
            checker.learn(word).unwrap();
            assert_eq!(checker.check(word).count(), 0);
            checker.unlearn(word).unwrap();
            assert_eq!(checker.check(word).count(), 1);
        }
    }

    // Each learned or ignored word is an entry of its own, as in Hunspell, so unlearning
    // another word doesn't take it away.
    #[test]
    #[cfg(all(unix, not(target_os = "macos")))]
    fn unlearn_keeps_other_case() {
        let _wordlist = WORDLIST.lock().unwrap_or_else(|e| e.into_inner());
        let mut checker = Checker::with_locale("en_US").unwrap();
        checker.learn("spellkitcasexyz").unwrap();
        checker.learn("Spellkitcasexyz").unwrap();
        checker.unlearn("spellkitcasexyz").unwrap();
        assert_eq!(checker.check("spellkitcasexyz").count(), 1);
        assert!(checker.has_learned("Spellkitcasexyz"));
        assert_eq!(checker.check("Spellkitcasexyz").count(), 0);
        checker.unlearn("Spellkitcasexyz").unwrap();
    }

    #[test]
    #[cfg(all(unix, not(target_os = "macos")))]
    fn unlearn_keeps_ignored_form() {
        let _wordlist = WORDLIST.lock().unwrap_or_else(|e| e.into_inner());
        let mut checker = Checker::with_locale("en_US").unwrap();
        checker.ignore("cats");
        checker.unlearn("cat").unwrap();
        assert_eq!(checker.check("cat").count(), 1);
        assert_eq!(checker.check("cats").count(), 0);
    }

    #[test]
    fn ignore_is_not_learn() {
        let mut a = Checker::with_locale("en_US").unwrap();
        a.ignore("spellkitignoreonlyxyz");
        drop(a);
        let b = Checker::with_locale("en_US").unwrap();
        assert!(!b.has_learned("spellkitignoreonlyxyz"));
    }
}
