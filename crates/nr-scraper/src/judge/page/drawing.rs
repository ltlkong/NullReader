//! What a browser drew of its page.

use serde::Deserialize;

use super::texts;
use crate::judge::tree::{NodeId, Tree};

/// What a browser drew of a page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drawing {
    /// The names, in lower case, of the body and of every element under it in document order.
    pub elements: String,
    /// The places in `elements` of those whose own text the browser did not draw.
    pub undrawn: Vec<u32>,
}

/// The most elements the parse and the drawing may differ by: more, and they are not of the same
/// page.
const MOST_EDITS: usize = 1000;

/// By node of `tree`, the parse of the page's HTML.
pub(crate) fn undrawn(
    tree: &dyn Tree,
    drawing: &Drawing,
    whole: bool,
) -> Result<Vec<bool>, String> {
    let mut listed = Vec::new();
    if let Some(body) = (0..tree.len() as NodeId).find(|n| tree.name(*n) == "body") {
        let mut n = body;
        while n < tree.end(body) {
            if !tree.is_element(n) {
                n += 1;
                continue;
            }
            listed.push(n);
            n = if texts::is_kept_template(tree, n) {
                tree.end(n)
            } else {
                n + 1
            };
        }
    }
    let parsed: Vec<&str> = listed.iter().map(|n| tree.name(*n)).collect();
    let drawn: Vec<&str> = drawing
        .elements
        .split(' ')
        .filter(|name| !name.is_empty())
        .collect();
    let places = aligned(&parsed, &drawn, MOST_EDITS, whole).ok_or_else(|| {
        if whole {
            format!(
                "its {} elements and the parse's {} differ by more than {MOST_EDITS}",
                drawn.len(),
                parsed.len()
            )
        } else {
            format!(
                "the first of its {} elements and the parse's {} of the page's first part \
                 differ by more than {MOST_EDITS}",
                drawn.len(),
                parsed.len()
            )
        }
    })?;
    let (runs, odd) = drawing.undrawn.as_chunks::<2>();
    if !odd.is_empty() {
        return Err(format!(
            "its runs of elements not drawn are {} numbers, not pairs",
            drawing.undrawn.len()
        ));
    }
    let mut undrawn_places = vec![false; drawn.len()];
    for [first, after] in runs {
        let run = undrawn_places
            .get_mut(*first as usize..*after as usize)
            .ok_or_else(|| {
                format!(
                    "its run of elements not drawn {first}..{after} is not of its {} elements",
                    drawn.len()
                )
            })?;
        run.fill(true);
    }
    let mut undrawn = vec![false; tree.len()];
    for (element, place) in listed.into_iter().zip(places) {
        undrawn[element as usize] = match place {
            Some(place) => undrawn_places[place],
            None => tree.parent(element).is_some_and(|p| undrawn[p as usize]),
        };
    }
    Ok(undrawn)
}

/// For each of `parsed`, its place among `drawn`.
fn aligned(
    parsed: &[&str],
    drawn: &[&str],
    most: usize,
    whole: bool,
) -> Option<Vec<Option<usize>>> {
    let alike = if whole {
        parsed == drawn
    } else {
        drawn.starts_with(parsed)
    };
    if alike {
        return Some((0..parsed.len()).map(Some).collect());
    }
    let (n, m) = (parsed.len() as isize, drawn.len() as isize);
    let most = most.min(parsed.len() + drawn.len()) as isize;
    // The furthest place in `parsed` reached on each diagonal (k = x - y), kept at `k + most + 1`.
    let mut furthest = vec![0isize; 2 * most as usize + 3];
    let at = |k: isize| (k + most + 1) as usize;
    // Each round's start, for the way back.
    let mut rounds: Vec<Vec<isize>> = Vec::new();
    for d in 0..=most {
        rounds.push(furthest[at(-d)..=at(d)].to_vec());
        for k in (-d..=d).step_by(2) {
            let down = k == -d || (k != d && furthest[at(k - 1)] < furthest[at(k + 1)]);
            let mut x = if down {
                furthest[at(k + 1)]
            } else {
                furthest[at(k - 1)] + 1
            };
            let mut y = x - k;
            while x < n && y < m && parsed[x as usize] == drawn[y as usize] {
                x += 1;
                y += 1;
            }
            furthest[at(k)] = x;
            // All of `parsed` lined up: with all of `drawn`, or, for the first part, with as much
            // of it as this way reached.
            if whole && x >= n && y >= m {
                return Some(way_back(&rounds, n, m));
            }
            if !whole && x >= n && y <= m {
                return Some(way_back(&rounds, n, y));
            }
        }
    }
    None
}

/// The places [`aligned`] found, read back from its rounds' starts.
#[expect(
    clippy::many_single_char_names,
    reason = "the alignment's lengths and indices, named as the algorithm names them"
)]
fn way_back(rounds: &[Vec<isize>], n: isize, m: isize) -> Vec<Option<usize>> {
    let mut places = vec![None; n as usize];
    let (mut x, mut y) = (n, m);
    for (d, before) in rounds.iter().enumerate().skip(1).rev() {
        let d = d as isize;
        let reached = |k: isize| before[(k + d) as usize];
        let k = x - y;
        let down = k == -d || (k != d && reached(k - 1) < reached(k + 1));
        let from_k = if down { k + 1 } else { k - 1 };
        let from_x = reached(from_k);
        let from_y = from_x - from_k;
        // The run of alike entries after this round's edit, then the edit.
        let (edited_x, edited_y) = if down {
            (from_x, from_y + 1)
        } else {
            (from_x + 1, from_y)
        };
        while x > edited_x && y > edited_y {
            x -= 1;
            y -= 1;
            places[x as usize] = Some(y as usize);
        }
        (x, y) = (from_x, from_y);
    }
    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        places[x as usize] = Some(y as usize);
    }
    places
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/page/drawing.rs"]
mod tests;
