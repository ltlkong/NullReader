//! A `srcset` parsed by the HTML Standard's algorithm.

use std::ops::Range;

/// An image candidate of a `srcset`, as written.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Candidate<'a> {
    /// Its address as written.
    pub url: &'a str,
    /// Its width descriptor (`640w`), px.
    pub width: Option<u64>,
    /// Its density descriptor (`2x`).
    pub density: Option<f64>,
}

/// Where the descriptor tokenizer stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    InDescriptor,
    InParens,
    AfterDescriptor,
}

/// The candidates of `srcset`, in order.
pub fn candidates(srcset: &str) -> Vec<Candidate<'_>> {
    read(srcset)
        .into_iter()
        .filter_map(|(address, descriptors)| {
            let (width, density) = descriptors?;
            Some(Candidate {
                url: &srcset[address],
                width,
                density,
            })
        })
        .collect()
}

/// Where each candidate's address stands in `srcset`, in order, those whose descriptors do not
/// parse among them.
pub(crate) fn addresses(srcset: &str) -> Vec<Range<usize>> {
    read(srcset)
        .into_iter()
        .map(|(address, _)| address)
        .collect()
}

/// A candidate as read: where its address stands, and its width and density by its descriptors.
type Read = (Range<usize>, Option<(Option<u64>, Option<f64>)>);

/// Every candidate of `srcset`, in order.
fn read(srcset: &str) -> Vec<Read> {
    let bytes = srcset.as_bytes();
    let mut position = 0;
    let mut found = Vec::new();
    loop {
        // Splitting loop: white space and commas between candidates.
        while position < bytes.len() && (is_space(bytes[position]) || bytes[position] == b',') {
            position += 1;
        }
        if position >= bytes.len() {
            return found;
        }
        let start = position;
        while position < bytes.len() && !is_space(bytes[position]) {
            position += 1;
        }
        let url = &srcset[start..position];
        let mut descriptors: Vec<&str> = Vec::new();
        let end = if url.ends_with(',') {
            start + url.trim_end_matches(',').len()
        } else {
            position = tokenize(srcset, position, &mut descriptors);
            start + url.len()
        };
        found.push((start..end, descriptors_of(&descriptors)));
    }
}

/// The descriptor tokenizer: the descriptors written from `position` to the comma that ends the
/// candidate (or the end), into `descriptors`.
fn tokenize<'a>(srcset: &'a str, mut position: usize, descriptors: &mut Vec<&'a str>) -> usize {
    let bytes = srcset.as_bytes();
    while position < bytes.len() && is_space(bytes[position]) {
        position += 1;
    }
    // Where the descriptor being read starts; none while it is empty.
    let mut current: Option<usize> = None;
    let mut state = State::InDescriptor;
    loop {
        let c = bytes.get(position).copied();
        match state {
            State::InDescriptor => match c {
                Some(c) if is_space(c) => {
                    if let Some(start) = current.take() {
                        descriptors.push(&srcset[start..position]);
                    }
                    state = State::AfterDescriptor;
                }
                Some(b',') => {
                    if let Some(start) = current.take() {
                        descriptors.push(&srcset[start..position]);
                    }
                    return position + 1;
                }
                Some(b'(') => {
                    current.get_or_insert(position);
                    state = State::InParens;
                }
                None => {
                    if let Some(start) = current.take() {
                        descriptors.push(&srcset[start..position]);
                    }
                    return position;
                }
                Some(_) => {
                    current.get_or_insert(position);
                }
            },
            State::InParens => match c {
                Some(b')') => state = State::InDescriptor,
                None => {
                    if let Some(start) = current.take() {
                        descriptors.push(&srcset[start..position]);
                    }
                    return position;
                }
                Some(_) => {}
            },
            State::AfterDescriptor => match c {
                Some(c) if is_space(c) => {}
                None => return position,
                Some(_) => {
                    state = State::InDescriptor;
                    // Read this character again, in the descriptor.
                    continue;
                }
            },
        }
        position += 1;
    }
}

/// A candidate's width and density by its descriptors; none when they do not parse.
fn descriptors_of(descriptors: &[&str]) -> Option<(Option<u64>, Option<f64>)> {
    let (mut width, mut density, mut height) = (None, None, None);
    for descriptor in descriptors {
        // Its kind is its last character, ASCII in every descriptor that parses.
        let kind = descriptor.as_bytes()[descriptor.len() - 1];
        if !kind.is_ascii() {
            return None;
        }
        let number = &descriptor[..descriptor.len() - 1];
        match kind {
            b'w' if is_integer(number) => {
                if width.is_some() || density.is_some() {
                    return None;
                }
                width = Some(number.parse::<u64>().ok().filter(|&w| w > 0)?);
            }
            b'x' if is_float(number) => {
                if width.is_some() || density.is_some() || height.is_some() {
                    return None;
                }
                density = Some(
                    number
                        .parse::<f64>()
                        .ok()
                        .filter(|d| d.is_finite() && *d >= 0.0)?,
                );
            }
            b'h' if is_integer(number) => {
                if height.is_some() || density.is_some() {
                    return None;
                }
                height = Some(number.parse::<u64>().ok().filter(|&h| h > 0)?);
            }
            _ => return None,
        }
    }
    if height.is_some() && width.is_none() {
        return None;
    }
    Some((width, density))
}

/// ASCII white space, as the HTML Standard names it.
fn is_space(c: u8) -> bool {
    matches!(c, b'\t' | b'\n' | b'\x0C' | b'\r' | b' ')
}

/// A valid non-negative integer: one or more ASCII digits.
fn is_integer(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|c| c.is_ascii_digit())
}

/// A valid floating-point number.
fn is_float(text: &str) -> bool {
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let text = text.strip_prefix('-').unwrap_or(text);
    let whole = digits(text);
    let mut rest = &text[whole..];
    let mut fraction = 0;
    if let Some(after) = rest.strip_prefix('.') {
        fraction = digits(after);
        if fraction == 0 {
            return false;
        }
        rest = &after[fraction..];
    }
    if whole == 0 && fraction == 0 {
        return false;
    }
    if let Some(after) = rest.strip_prefix(['e', 'E']) {
        let after = after.strip_prefix(['-', '+']).unwrap_or(after);
        let exponent = digits(after);
        return exponent > 0 && exponent == after.len();
    }
    rest.is_empty()
}

#[cfg(test)]
#[path = "../../tests/unit/address/srcset.rs"]
mod tests;
