//! The lines of short links at the Markdown's start and end, left out as the frame where markup
//! names none ([`FrameLines`] defines a frame line).

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use crate::caller::FrameLines;

/// An image, its words captured: `![words](address "title")` or `![words][n]`.
static IMAGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"!\[([^\]]*)\](?:\((?:<[^>]*>|[^)\s]*)(?:\s+"[^"]*")?\)|\[\d+\])"#)
        .expect("a pattern")
});

/// A link, its words captured: `[words](address "title")` or `[words][n]`.
static LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\[([^\]]*)\](?:\((?:<[^>]*>|[^)\s]*)(?:\s+"[^"]*")?\)|\[\d+\])"#)
        .expect("a pattern")
});

/// What a line of links may hold besides them.
static BETWEEN_LINKS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\s*_|·•/\-–—,]*$").expect("a pattern"));

/// A paragraph's start that makes it a heading, a list item, a quote, a table, a code block or a
/// thematic break.
static BLOCK_START: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:#{1,6}\s|[-*+]\s|\d{1,9}[.)]\s|>|\||```|~~~|---|\*\*\*)").expect("a pattern")
});

/// The part of the Markdown within the lines of the frame at its start and end.
pub(crate) fn within_frame_lines(
    markdown: &str,
    frame: &FrameLines,
    keep_trailing_links: bool,
) -> Range<usize> {
    let paragraphs: Vec<&str> = markdown.split("\n\n").collect();
    let first = frame_lines_among(paragraphs.iter().copied(), frame);
    if first == paragraphs.len() {
        return 0..markdown.len();
    }
    let end = if keep_trailing_links {
        paragraphs.len()
    } else {
        paragraphs.len() - frame_lines_among(paragraphs[first..].iter().rev().copied(), frame)
    };
    let length = |paragraphs: &[&str]| -> usize {
        paragraphs.iter().map(|paragraph| paragraph.len() + 2).sum()
    };
    let start = length(&paragraphs[..first]);
    start..start + length(&paragraphs[first..end]).saturating_sub(2)
}

/// How many of `paragraphs`, taken in order, are lines of the frame.
fn frame_lines_among<'a>(paragraphs: impl Iterator<Item = &'a str>, frame: &FrameLines) -> usize {
    let mut lines = 0;
    let mut links = 0;
    for paragraph in paragraphs {
        let Some(held) = frame_links_of(paragraph, frame) else {
            break;
        };
        links += held;
        if links > frame.most_links {
            return 0;
        }
        lines += 1;
    }
    lines
}

/// How many links and images a paragraph holds where it is a line of the frame; none where it is
/// not.
fn frame_links_of(paragraph: &str, frame: &FrameLines) -> Option<usize> {
    if paragraph.contains('\n')
        || BLOCK_START.is_match(paragraph)
        || holds_unlinked_image(paragraph)
    {
        return None;
    }
    let images: Vec<&str> = IMAGE
        .captures_iter(paragraph)
        .map(|found| found.get(1).map_or("", |words| words.as_str().trim()))
        .collect();
    let without_images = IMAGE.replace_all(paragraph, " ");
    let links: Vec<&str> = LINK
        .captures_iter(&without_images)
        .map(|found| found.get(1).map_or("", |words| words.as_str().trim()))
        .collect();
    let held = links.len() + images.len();
    let short = |words: &&str| {
        words.chars().count() <= frame.link_most_characters
            && words.split_whitespace().count() <= frame.link_most_words
    };
    let framing = held > 0
        && links.len() <= frame.line_most_links
        && links.iter().chain(&images).all(short)
        && BETWEEN_LINKS.is_match(&LINK.replace_all(&without_images, " "));
    framing.then_some(held)
}

/// Whether a paragraph shows a picture that is no link's (`![` not right after a link's `[`).
fn holds_unlinked_image(paragraph: &str) -> bool {
    paragraph
        .match_indices("![")
        .any(|(at, _)| !paragraph[..at].ends_with('['))
}

#[cfg(test)]
#[path = "../../tests/unit/write/frame_lines.rs"]
mod tests;
