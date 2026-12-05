//! Which of the rules' `named` patterns name an element.

use regex::Regex;
use xxhash_rust::xxh3::xxh3_64;

/// Names remembered at a time; one more takes another's place.
const REMEMBERED: usize = 512;

/// The patterns that name an element, one bit each.
#[derive(Clone, Copy)]
pub(super) struct Names(u32);

impl Names {
    /// One more element for each pattern that names it.
    pub(super) fn count(self, counts: &mut [u64]) {
        let mut left = self.0;
        while left != 0 {
            counts[left.trailing_zeros() as usize] += 1;
            left &= left - 1;
        }
    }
}

/// `any`: one pattern of them all, which most names fail at once.
fn naming(name: &str, patterns: &[Regex], any: Option<&Regex>) -> u32 {
    if any.is_some_and(|any| !any.is_match(name)) {
        return 0;
    }
    patterns
        .iter()
        .enumerate()
        .filter(|(_, pattern)| pattern.is_match(name))
        .fold(0, |names, (at, _)| names | 1 << at)
}

/// What was said of the names met, by each name's hash.
#[derive(Default)]
pub(super) struct Remembered {
    said: Vec<(u64, u32)>,
}

impl Remembered {
    /// What `say` says of `name`, asked the first time the name is met.
    pub(super) fn of(&mut self, name: &str, say: impl FnOnce() -> u32) -> u32 {
        if self.said.is_empty() {
            self.said = vec![(0, 0); REMEMBERED];
        }
        // Never 0, which is a place still empty.
        let hash = xxh3_64(name.as_bytes()) | 1;
        let place = &mut self.said[(hash >> 1) as usize % REMEMBERED];
        if place.0 != hash {
            *place = (hash, say());
        }
        place.1
    }
}

/// What the patterns said of the names met.
#[derive(Default)]
pub(super) struct Named {
    remembered: Remembered,
}

impl Named {
    fn remembered(&mut self, name: &str, patterns: &[Regex], any: Option<&Regex>) -> u32 {
        self.remembered.of(name, || naming(name, patterns, any))
    }

    /// Which of `patterns` name an element of `tag` with this class and id, drawing this `symbol`
    /// (an svg `use`'s address).
    pub(super) fn of(
        &mut self,
        patterns: &[Regex],
        any: Option<&Regex>,
        tag: &str,
        class: Option<&str>,
        id: Option<&str>,
        symbol: Option<&str>,
    ) -> Names {
        let mut names = 0;
        if let Some(class) = class.filter(|class| !class.is_empty()) {
            names |= self.remembered(class, patterns, any);
        }
        if let Some(id) = id.filter(|id| !id.is_empty()) {
            names |= naming(id, patterns, any);
        }
        if tag.contains('-') {
            names |= self.remembered(tag, patterns, any);
        }
        if let Some((_, symbol)) = symbol.and_then(|address| address.split_once('#')) {
            names |= naming(symbol, patterns, any);
        }
        Names(names)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/inspect/names.rs"]
mod tests;
