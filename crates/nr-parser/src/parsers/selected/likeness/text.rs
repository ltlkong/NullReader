//! Text as the likeness reads it: cut to a bound, and how alike two texts are, the Dice coefficient
//! of their character bigrams, linear in their length but for a sort.

/// `text` cut to its first `most` characters.
pub(super) fn cut(mut text: String, most: usize) -> String {
    if let Some((at, _)) = text.char_indices().nth(most) {
        text.truncate(at);
    }
    text
}

/// A text whose bigrams are counted once, to be compared with many.
#[derive(Debug)]
pub(super) struct Grams {
    text: String,
    /// How many characters it has.
    chars: usize,
    /// Its bigrams, each two characters as one number, sorted.
    grams: Vec<u64>,
}

impl Grams {
    pub(super) fn of(text: impl Into<String>) -> Self {
        let text = text.into();
        let (chars, grams) = bigrams(&text);
        Self { text, chars, grams }
    }

    /// How alike `other` is, 0 to 1.
    pub(super) fn likeness(&self, other: &str) -> f64 {
        if self.text == other {
            return 1.0;
        }
        if self.chars < 2 {
            return 0.0;
        }
        let (chars, grams) = bigrams(other);
        if chars < 2 {
            return 0.0;
        }
        let hits = shared(&self.grams, &grams);
        (2 * hits) as f64 / (self.chars + chars - 2) as f64
    }
}

/// How many characters `text` has, and its bigrams, sorted.
fn bigrams(text: &str) -> (usize, Vec<u64>) {
    let mut grams = Vec::with_capacity(text.len());
    let mut chars = 0;
    let mut previous = None;
    for c in text.chars() {
        chars += 1;
        if let Some(p) = previous {
            grams.push((u64::from(u32::from(p)) << 32) | u64::from(u32::from(c)));
        }
        previous = Some(c);
    }
    grams.sort_unstable();
    (chars, grams)
}

/// How many of two sorted lists' items both have, each as often as both have it.
fn shared(first: &[u64], second: &[u64]) -> usize {
    let (mut i, mut j, mut hits) = (0, 0, 0);
    while i < first.len() && j < second.len() {
        match first[i].cmp(&second[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                hits += 1;
                i += 1;
                j += 1;
            }
        }
    }
    hits
}
