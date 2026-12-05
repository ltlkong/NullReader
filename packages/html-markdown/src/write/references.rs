//! Addresses by reference.

use std::collections::HashMap;
use std::fmt::Write;
use std::ops::Range;

use super::escape::destination;

/// The addresses named, numbered from 1 in the order first met.
#[derive(Default)]
pub(crate) struct Addresses<'t> {
    numbers: HashMap<&'t str, usize>,
    named: Vec<&'t str>,
}

impl<'t> Addresses<'t> {
    /// An address's number: its own, or the next.
    pub(crate) fn number(&mut self, address: &'t str) -> usize {
        let next = self.named.len() + 1;
        let number = *self.numbers.entry(address).or_insert(next);
        if number == next {
            self.named.push(address);
        }
        number
    }
}

/// A number written in an address's place.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Label {
    /// Where its first digit stands in what is written.
    pub(crate) at: usize,
    /// The number written.
    pub(crate) number: usize,
}

impl Label {
    /// How many bytes its number is written with.
    fn len(self) -> usize {
        self.number.checked_ilog10().unwrap_or(0) as usize + 1
    }
}

/// `kept` of `markdown`, each label in it numbered again in the order they stand, and the addresses
/// they name listed after it.
pub(crate) fn listed(
    markdown: &str,
    kept: Range<usize>,
    labels: &[Label],
    addresses: &Addresses<'_>,
) -> (String, usize) {
    let mut out = String::with_capacity(kept.len());
    let mut renumbered = vec![0; addresses.named.len()];
    let mut listed: Vec<&str> = Vec::new();
    let mut from = kept.start;
    for &label in labels.iter().filter(|label| kept.contains(&label.at)) {
        let number = &mut renumbered[label.number - 1];
        if *number == 0 {
            listed.push(addresses.named[label.number - 1]);
            *number = listed.len();
        }
        out.push_str(&markdown[from..label.at]);
        write!(out, "{number}").expect("a number written");
        from = label.at + label.len();
    }
    out.push_str(&markdown[from..kept.end]);
    if !listed.is_empty() {
        out.push_str("\n\n---\n");
        for (at, address) in listed.iter().enumerate() {
            write!(out, "\n[{}]: {}", at + 1, destination(address)).expect("a line written");
        }
    }
    (out, listed.len())
}

#[cfg(test)]
#[path = "../../tests/unit/write/references.rs"]
mod tests;
