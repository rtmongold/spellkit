# Spellkit

Cross-platform native spell checking for Rust.

[![On crates.io](https://img.shields.io/crates/v/spellkit.svg)](https://crates.io/crates/spellkit)
![Downloads](https://img.shields.io/crates/d/spellkit?style=flat-square)
[![CI](https://github.com/rtmongold/spellkit/actions/workflows/ci.yml/badge.svg)](https://github.com/rtmongold/spellkit/actions/workflows/ci.yml)
[![Docs](https://docs.rs/spellkit/badge.svg)](https://docs.rs/spellkit)

## Why Spellkit?

Use the spell-checking facilities already on the user's system.

| Platform | Backend |
| -------- | ------- |
| macOS    | [`NSSpellChecker`] |
| Windows  | [`ISpellChecker`] (Windows Spell Checker) |
| Linux / other Unix | [`Hunspell`] with system dictionaries (or [Spellbook] with the `spellbook` feature) |

[`ISpellChecker`]: https://docs.microsoft.com/en-us/windows/desktop/api/spellcheck/nn-spellcheck-ispellchecker
[`NSSpellChecker`]: https://developer.apple.com/documentation/appkit/nsspellchecker
[`Hunspell`]: https://hunspell.github.io/

Applications should not reimplement macOS, Windows, and Hunspell separately. Spellkit is one small API over those backends.

This project is **based on** [euclio/spellbound](https://github.com/euclio/spellbound) (last upstream commit 2020).

## What Spellkit is not

Spellkit does **not** bundle dictionaries or implement its own spelling algorithm. It wraps the platform backend and uses system / installed dictionaries. Behavior can differ across operating systems where the APIs differ.

That is the distinction from crates that ship an engine and word lists (for example Spellbook). The optional `spellbook` feature checks with Spellbook, a pure-Rust spell checker that reads Hunspell dictionaries, but still uses the system's dictionaries and bundles none.

## Quick start

    cargo add spellkit

```rust
use spellkit::Checker;

fn main() -> Result<(), spellkit::Error> {
    let checker = Checker::new()?;

    for err in checker.check("I havv a spelling error.") {
        println!("{} @ {}..{}", err.text(), err.start(), err.end());
        for suggestion in checker.suggest(err.text()) {
            println!("  → {suggestion}");
        }
    }
    Ok(())
}
```

`Checker::locale()` is the language this instance is using. `Checker::available_locales()` lists what the OS can check.

```rust
use spellkit::Checker;

fn main() -> Result<(), spellkit::Error> {
    println!("available: {:?}", Checker::available_locales());
    let checker = Checker::new()?;
    println!("using: {}", checker.locale());
    Ok(())
}
```

## Features

- Cross-platform: macOS, Windows, Linux
- System dictionaries (no files shipped in the crate)
- Suggestions (up to 10)
- Locale via `with_locale` (`en_US` and `en-US` both work)
- `is_correct` for a single word (rejects empty / multi-word / punctuation-only)
- Temporary ignored words (`ignore` is per checker, not global)
- Persistent learn/unlearn (`learn` / `unlearn` / `has_learned`)
- UTF-8 byte ranges (`start` / `end` / `range`)
- Small API

## Platform support

| | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Backend | Hunspell (or Spellbook) | NSSpellChecker | ISpellChecker |
| `Checker::new()` | `LC_ALL` / `LC_CTYPE` / `LANG` if a dict exists, else `en_US` / `en_GB` / `en` | system language | user locale, else `en-US` |
| Unknown `with_locale` | `Error::DictionaryNotFound` (paths searched) | `Error::UnsupportedLocale` | `Error::UnsupportedLocale` |
| Empty locale | `Error::InvalidLocale` | `Error::InvalidLocale` | `Error::InvalidLocale` |
| Suggestions | yes | yes | yes |
| `ignore` | yes (this handle only) | yes (this document tag only) | yes (this checker only) |
| `learn` / `unlearn` | personal `$XDG_DATA_HOME/spellkit/<locale>.words` + Hunspell (or Spellbook) | `learnWord` / `unlearnWord` | `Add` / `ISpellChecker2::Remove` |
| `has_learned` | personal wordlist set | `hasLearnedWord` | scan `default.dic` |
| `available_locales` | stems with both `.aff` and `.dic` (`DICPATH`, XDG, system dirs, Flatpak) | `availableLanguages` | `SupportedLanguages` |
| `Send` / `Sync` | no | no | no |

Linux dictionary search order: `DICPATH`, then `$XDG_DATA_HOME/hunspell` (or `~/.local/share/hunspell`), then the built-in system paths, then each `$XDG_DATA_DIRS` entry plus `/hunspell` (default `/usr/local/share:/usr/share`), then Flatpak `/app/share/hunspell` and host mounts `/run/host/usr/share/hunspell` and `/run/host/usr/share/myspell/dicts`. Duplicates are skipped.

On Linux, `with_locale("en")` tries `en`, then `en_US`, then `en_GB`. A regional tag like `en_AU` does not fall back to another region.

Word breaks are **not** identical: Linux uses the dictionary `.aff` (`WORDCHARS` / `ICONV`), skips URLs and emails, and trims edge quotes; macOS and Windows use the OS checker.

## How it works

`Checker` is a thin wrapper. On each OS it calls the native API, then converts misspelling ranges to UTF-8 byte offsets into the original `&str`.

## Spellkit vs other approaches

**Why not Spellbook?** Use Spellbook when you want a portable engine and bundled (or app-shipped) dictionaries. Use Spellkit when you want the OS dictionaries, native suggestions, and minimal integration. On Linux, Spellkit's `spellbook` feature checks with Spellbook in place of the Hunspell library, still with the system's dictionaries (see [Without the Hunspell library](#without-the-hunspell-library)).

**Why not Hunspell directly?** You would own dictionary discovery, FFI, and a second implementation for macOS and Windows. Spellkit is that integration.

**Why not ispell?** You would own an external process, its lifetime, and the command protocol. Spellkit stays in-process.

## Errors

- empty locale → `Error::InvalidLocale`
- Linux missing `.aff`/`.dic` → `Error::DictionaryNotFound` (includes search paths)
- macOS / Windows language not installed → `Error::UnsupportedLocale`
- backend failed to start (null Hunspell handle, a dictionary Spellbook can't read, COM factory, empty macOS language) → `Error::InitializationFailed`

## Linux packages

- Arch: `pacman -S hunspell hunspell-en_us pkgconf`
- Debian/Ubuntu: `apt install libhunspell-dev hunspell-en-us pkg-config`
- Extra languages used in CI: `hunspell-de-de`, `hunspell-fr` (and `hunspell-de-at-frami` with the `spellbook` feature)

Build needs the Hunspell development package and pkg-config. Runtime needs the Hunspell shared library and language dictionaries. A missing `.so` fails when the process loads, not as `Error::*`.

Without a dictionary, `Checker::new()` returns `Error::DictionaryNotFound`.

### Without the Hunspell library

The optional `spellbook` feature checks with [Spellbook], a pure-Rust spell checker that reads Hunspell dictionaries, instead of linking the Hunspell library:

    cargo add spellkit --features spellbook

It needs no system library or pkg-config, only the dictionaries (`hunspell-en-us`, ...). Dictionary search, word breaks and the personal wordlist are the same. The main differences from the Hunspell library:

- Dictionaries must be UTF-8 or ISO8859-1 (`SET` in the `.aff`), and some distributions' dictionaries fail, such as Ubuntu 24.04's Polish and Greek (other encodings) and Danish, Turkish and Hungarian (quirks only the Hunspell library tolerates). They return `Error::InitializationFailed`, and `Checker::new()` then doesn't fall back to another language.
- `available_locales()` still lists dictionaries the feature can't load.
- Spellbook is its own implementation, so a few words can be judged differently (some Esperanto words the Hunspell library accepts, for example).
- Suggestions can differ: other words, not only another order.
- Learned and ignored words aren't accepted in all of Hunspell's case forms: after `ignore("McZorble")`, Hunspell also accepts `MCZORBLE`, Spellbook doesn't. A word the dictionary forbids (`Arbeitsgeber` in German) or that was unlearned is accepted after `ignore` or `learn` only exactly as written.
- The feature switches the engine for the whole build: if any crate in the dependency graph enables it, every `Checker` uses Spellbook.

Spellbook is MPL-2.0 and only built with the feature. The feature does nothing on macOS and Windows.

[Spellbook]: https://github.com/helix-editor/spellbook

## Examples

    cargo run --example check -- "I havv a spelling error."
    cargo run --example suggestions -- "I beleeve I can fly"
    cargo run --example locale
    cargo run --example highlight
    cargo run --example ui_integration
    cargo run --example learn

## Threading

`Checker` is not `Send` or `Sync`. Create and use it on one thread only (typically the UI thread).

A common pattern is a `thread_local!` slot that owns the checker for that thread:

```rust
use std::cell::RefCell;

thread_local! {
    static CHECKER: RefCell<Option<spellkit::Checker>> = const { RefCell::new(None) };
}
```

Do not move a `Checker` into `std::thread::spawn`, rayon, or async tasks. On macOS, Spellkit also serializes access to the shared `NSSpellChecker`.

If checking on the UI thread is too slow, spawn a **dedicated owning thread**, create the `Checker` **inside** that thread, and exchange `(revision, String)` / `(revision, ranges)` over channels. Drop replies whose `revision` is stale. Do not put `Checker` in a `Mutex` and share it across threads.

## Integrating in a UI

1. Own one `Checker` on the UI thread (`thread_local!` or a field that never crosses threads).
2. Recreate on locale change. On `DictionaryNotFound` / `UnsupportedLocale` /
   `InitializationFailed`, soft-disable spellcheck (log and continue).
3. On text change: `check(&text)` and underline with `err.range()`. For the word under
   the caret, call `suggest(err.text())` (at most 10 suggestions).
4. Session ignore: `checker.ignore(word)`. For durable words use `checker.learn(word)` (OS/user
   dictionary; on Linux a Spellkit XDG wordlist).
5. Optional debounce (~100-200 ms) and/or an owning worker thread with a revision token
   (see Threading). Never send `Checker` across threads.
6. Worked example: `examples/ui_integration.rs`.

## Documentation

- [docs.rs/spellkit](https://docs.rs/spellkit)
- [CHANGELOG.md](CHANGELOG.md)

## Contributing

Issues and PRs: [github.com/rtmongold/spellkit](https://github.com/rtmongold/spellkit)

## License

MIT OR Apache-2.0

## Credits

Originally by [Andy Russell](https://github.com/euclio). Maintained as `spellkit` by Robert Mongold.
