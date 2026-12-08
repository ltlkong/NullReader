# pdf-inspector: report and fix prepared for firecrawl/pdf-inspector (not submitted)

This folder carries pdf-inspector 1.27.2 with two fixes (`pdf-inspector/` is the
crates.io release with `0001-convert-ends-a-list-or-quote-before-a-paragraph.patch`
and `0002-format-writes-labels-markdown-marks-no-list-by-as-bullets.patch`
applied, in that order; its manifest is the release's, which lists no examples, tests or
benches). Every workspace that builds pdf-inspector (anydoc's PDF reader, which
`doc-markdown` uses) takes it through `[patch.crates-io]` in its `Cargo.toml`
(the repository's, `../../Cargo.toml`, and each workspace built on its crates).

To drop it: once a pdf-inspector release fixes both, and anydoc depends on that
release, remove the `pdf-inspector` line of `[patch.crates-io]` from each of
those workspaces and this folder. A release fixes the first when text that follows a
list item or a block quote is written after a blank line (the first issue's
test below passes on it, and so does `doc-markdown`'s
`a_paragraph_right_after_a_list_is_its_own`), and the second when an item
labelled `a)`, `(a)`, `(1)` or `1.5` is written as a Markdown list item (the
second issue's test passes, and so does `doc-markdown`'s
`items_labelled_by_letters_or_brackets_are_a_list`; both tests are in
`../doc-markdown/tests/unit/document/mod.rs`).

To rebuild `pdf-inspector/` from a release: copy the crate from the cargo
registry (`src/`, `external/`, `docs/`, `Cargo.toml`, `LICENSE` and
`pdf_inspector.pyi`: what its manifest's `include` lists; not its
`Cargo.lock`, `Cargo.toml.orig` or `.cargo_vcs_info.json`), and inside it
`patch -p1 < 0001-convert-ends-a-list-or-quote-before-a-paragraph.patch`, then
`patch -p1 < 0002-format-writes-labels-markdown-marks-no-list-by-as-bullets.patch`.

What follows are the issues and the pull requests' text, for the owner to file
under their account if they decide to.

---

## Issue: a paragraph written right after a list or a block quote is read as part of it

### Summary

`to_markdown_from_lines` and `to_markdown_from_lines_with_tables_and_images`
(`src/markdown/convert.rs`) write each list item, and each block-quote line,
ended by a single newline. When the next line is body text (or a caption), it
is written straight after that newline, with no blank line between them:

```markdown
- Sencha, one minute
- Bancha, thirty seconds
A second steeping takes a little less time.
```

```markdown
> Tea is the cup of humanity.
So the book says.
```

CommonMark reads a line of text that follows a list item or a block quote
with no blank line as a lazy continuation line
(https://spec.commonmark.org/0.31.2/#lazy-continuation-line): the paragraph
becomes the end of the last list item, or of the quote. Rendered, or read by
any CommonMark parser (pulldown-cmark, comrak, markdown-it, cmark), the first
example is a list of two items, the second of which is
`Bancha, thirty seconds A second steeping takes a little less time.`; the
second example is one quote holding both sentences.

A PDF lays a list out and then goes on with body text all the time, so the
paragraph after a list is lost into it whenever no heading comes between
them. The same happens to a caption (`Figure 1: …`) written after a list or a
quote, and to the short text a fenced code block shorter than three
characters is written as.

Headings, fenced code blocks, block quotes and bullet lists can interrupt a
paragraph, so they are read right after a list or quote line; tables and
images are inserted after a blank line already. Only text that cannot start a
block of its own is continued.

### Reproduce

As a unit test in `src/markdown/convert.rs`'s `tests` module (which has
`make_item` and `make_line`):

```rust
/// A list's and a quote's lines each end with one newline, and CommonMark
/// reads text on the next line as a lazy continuation of the last item or
/// of the quote: text after either starts after a blank line.
#[test]
fn text_after_a_list_or_a_quote_starts_its_own_paragraph() {
    let at = |text: &str, x: f32, y: f32, mcid: Option<i64>| {
        let mut item = make_item(text, 1, mcid);
        item.x = x;
        item.y = y;
        make_line(vec![item])
    };
    let lines = || {
        vec![
            at("• Sencha, the everyday tea", 90.0, 700.0, None),
            at("• Matcha, ground to a powder", 90.0, 686.0, None),
            at("Both are steamed soon after picking,", 72.0, 660.0, None),
            at("and dried the same day.", 72.0, 646.0, None),
            at("• Hojicha, roasted", 90.0, 620.0, None),
            at("Figure 1: The leaves of each", 72.0, 590.0, None),
        ]
    };
    let expected = "- Matcha, ground to a powder\n\nBoth are steamed";
    let caption = "- Hojicha, roasted\n\nFigure 1: The leaves of each";
    let md = to_markdown_from_lines(lines(), MarkdownOptions::default());
    assert!(md.contains(expected), "{md:?}");
    assert!(md.contains(caption), "{md:?}");
    let md = to_markdown_from_lines_with_tables_and_images(
        lines(),
        MarkdownOptions::default(),
        HashMap::new(),
        HashMap::new(),
        &HashMap::new(),
        &HashSet::new(),
        None,
    );
    assert!(md.contains(expected), "{md:?}");
    assert!(md.contains(caption), "{md:?}");

    let quoted = vec![
        at("Tea is the cup of humanity.", 72.0, 700.0, Some(0)),
        at("So the book says, and so", 72.0, 660.0, Some(1)),
        at("its readers say after it.", 72.0, 646.0, Some(2)),
    ];
    let roles = HashMap::from([(1u32, HashMap::from([(0i64, StructRole::BlockQuote)]))]);
    let md = to_markdown_from_lines_with_tables_and_images(
        quoted,
        MarkdownOptions::default(),
        HashMap::new(),
        HashMap::new(),
        &HashMap::new(),
        &HashSet::new(),
        Some(&roles),
    );
    assert!(
        md.contains("> Tea is the cup of humanity.\n\nSo the book says,"),
        "{md:?}"
    );
}
```

On 1.27.2 it fails at its first assertion:

```text
"- Sencha, the everyday tea\n- Matcha, ground to a powder\nBoth are steamed soon after picking, and dried the same day.\n\n- Hojicha, roasted\nFigure 1: The leaves of each\n"
```

With a PDF: a few bullet items indented under body text, then a paragraph at
the body's margin, no heading between; `pdf2md` writes the paragraph on the
line after the last item.

### Fix

One function, `open_paragraph`, called wherever a paragraph is opened (body
text with no paragraph open, a caption, the text a too-short code block is
written as), in both converters: when the output ends with exactly one newline
(a list item's or a quote line's end), it writes a blank line first. A
paragraph that follows a heading, a table, an image, a page break or another
paragraph already starts after a blank line, so nothing else changes; after a
closing code fence it now starts after a blank line as well, which reads the
same. With it, the crate's own tests that 1.27.2 passes all still pass.

---

## Pull request: write a blank line between a list or a quote and the paragraph after it

A list item and a block-quote line are written ended by a single newline, and
a paragraph or caption that followed was written right after it, so a
CommonMark reader took the paragraph as a lazy continuation of the last list
item or of the quote. `open_paragraph` writes a blank line before a paragraph
opened after such a line, in `to_markdown_from_lines` and
`to_markdown_from_lines_with_tables_and_images`. Adds
`text_after_a_list_or_a_quote_starts_its_own_paragraph`.

---

## Issue: an item labelled `a)`, `(a)`, `(1)` or `1.5` is written as no list item

### Summary

`is_list_item` (`src/markdown/classify.rs`) takes a line labelled `a.`, `a)`,
`(a)`, `(1)` or a number followed by `.` or `)` for a list item, and
`format_list_item` keeps every label but a bullet as it is ("markdown supports
them"). Markdown supports only a number of one to nine digits followed by `.`
or `)` and a space (https://spec.commonmark.org/0.31.2/#ordered-list-marker).
Every other label marks no list, so the items, each written ended by a single
newline, are read as the lines of one paragraph:

```markdown
a) Sencha at seventy degrees
b) Gyokuro at sixty degrees
```

reads as the one paragraph `a) Sencha at seventy degrees b) Gyokuro at sixty
degrees`; so do `(1) …`, `(a) …`, `a. …` and `1.5 …` items.

### Test

```rust
#[test]
fn format_list_item_writes_other_labels_as_bullets() {
    assert_eq!(format_list_item("a) First"), "- a) First");
    assert_eq!(format_list_item("(b) Second"), "- (b) Second");
    assert_eq!(format_list_item("(1) Third"), "- (1) Third");
    assert_eq!(format_list_item("1.5 Section"), "- 1.5 Section");
}
```

### Fix

`format_list_item` keeps a label as it is only where CommonMark reads it as an
ordered list item's marker (`starts_with_ordered_marker`: one to nine digits,
`.` or `)`, then a space or the end); any other label `is_list_item` took is
written as a bullet item that keeps the PDF's own label (`- a) First`), so no
item's words are lost and each stays an item.

---

## Pull request: write list items whose label Markdown reads as no marker as bullets

`format_list_item` wrote every label but a bullet as it came, so items labelled
`a)`, `(a)`, `(1)`, `a.` or `1.5` were read by a CommonMark reader as one
paragraph. It now keeps a label only where CommonMark reads an ordered list
marker and writes any other as a bullet item keeping its label. Adds
`format_list_item_keeps_markdown_ordered_markers` and
`format_list_item_writes_other_labels_as_bullets`.
