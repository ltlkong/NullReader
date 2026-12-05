//! Whether a script, stylesheet or font URL names its content, one sign that a cookie-bearing
//! response is the same for every visitor.

use std::sync::LazyLock;

use regex::Regex;
use url::{Position, Url};

/// A run of hex digits long enough that no word or number is one: a content digest.
static LONG_HEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("[0-9a-fA-F]{16,}").expect("compiles"));

/// A whole word of hex digits as build tools cut a digest short: 8 is the shortest they write.
static SHORT_HEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^[0-9a-fA-F]{8,15}$").expect("compiles"));

/// What separates the words of an address.
static NOT_ALPHANUMERIC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("[^0-9A-Za-z]+").expect("compiles"));

/// A file name's extension, `.min` and a source map's included.
static EXTENSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i:\.min)?\.[A-Za-z0-9]+(?i:\.map)?$").expect("compiles"));

/// A digest in base64url or base32 as Rollup and esbuild write one, the last part of a file name
/// after its name.
static BUILD_HASH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[-.]([A-Za-z0-9_-]{8,12})$").expect("compiles"));

/// A file name that is a digest whole, as Vite and Rollup write one with `[hash]` alone.
static WHOLE_NAME_HASH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^[A-Za-z0-9_-]{8,32}$").expect("compiles"));

/// A folder named by a deploy's version, a long number after `version` or `v`.
static VERSION_FOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?i:version|v)[0-9]{6,}$").expect("compiles"));

/// Whether `url`'s path or query names its content (the module above).
pub(super) fn is_content_hashed(url: &Url) -> bool {
    let path = url.path();
    let place = &url[Position::BeforePath..Position::AfterQuery];
    if LONG_HEX
        .find_iter(place)
        .any(|run| has_digit_and_hex_letter(run.as_str()))
    {
        return true;
    }
    if NOT_ALPHANUMERIC
        .split(place)
        .any(|word| SHORT_HEX.is_match(word) && has_digit_and_hex_letter(word))
    {
        return true;
    }
    let (folders, file_name) = path.rsplit_once('/').unwrap_or(("", path));
    if folders
        .split('/')
        .any(|folder| VERSION_FOLDER.is_match(folder))
    {
        return true;
    }
    let name = EXTENSION.replace(file_name, "");
    if WHOLE_NAME_HASH.is_match(&name) && has_mixed_case_and_digit(&name) {
        return true;
    }
    BUILD_HASH.captures(&name).is_some_and(|found| {
        let hash = &found[1];
        hash.bytes().any(|b| b.is_ascii_digit()) && hash.bytes().any(|b| b.is_ascii_alphabetic())
    })
}

/// Whether a word holds a digit, a capital and a small letter.
fn has_mixed_case_and_digit(word: &str) -> bool {
    word.bytes().any(|b| b.is_ascii_digit())
        && word.bytes().any(|b| b.is_ascii_uppercase())
        && word.bytes().any(|b| b.is_ascii_lowercase())
}

/// Whether a word holds a digit and one of the letters a hex digit can be.
fn has_digit_and_hex_letter(word: &str) -> bool {
    word.bytes().any(|b| b.is_ascii_digit())
        && word
            .bytes()
            .any(|b| matches!(b.to_ascii_lowercase(), b'a'..=b'f'))
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/requests/hashed.rs"]
mod tests;
