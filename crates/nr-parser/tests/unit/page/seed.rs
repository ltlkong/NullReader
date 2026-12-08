//! The parsers' seed: the set that holds the page parts found, and the page parts read and checked,
//! when a parser takes the sets.

use nr_shared::seed::Docs;

use super::*;
use crate::page::pages::parser_dir;

/// The base set's documents.
fn base() -> Docs {
    nr_shared::seed::files::read_dir(&parser_dir()).unwrap()
}

fn set(name: &str, docs: Docs) -> NamedSet {
    NamedSet {
        name: name.into(),
        files: docs,
    }
}

/// `sets` as a parser takes them.
fn take(sets: &[NamedSet]) -> Result<PageParts, String> {
    ParserSeed::merge(sets).and_then(ParserSeed::compile)
}

/// Why the base set with `from` written as `to` in its `parts.yaml` is refused.
fn refused(from: &str, to: &str) -> String {
    let mut docs = base();
    let text = docs.get_mut(PARTS).unwrap();
    assert!(text.contains(from), "{from}");
    *text = text.replace(from, to);
    take(&[set("base", docs)]).unwrap_err()
}

#[test]
fn the_base_set_checks() {
    take(&[set("base", base())]).unwrap();
}

#[test]
fn the_page_parts_are_in_one_set() {
    let e = take(&[set("base", base()), set("mine", base())]).unwrap_err();
    assert_eq!(e, "parts.yaml is in two sets: base and mine");
    let e = take(&[set("base", Docs::new())]).unwrap_err();
    assert_eq!(e, "no parts.yaml");
    // Another set may hold none.
    take(&[set("base", base()), set("mine", Docs::new())]).unwrap();
}

#[test]
fn the_page_parts_are_checked() {
    // Not YAML the schema reads.
    let mut unread = Docs::new();
    unread.insert(PARTS.into(), "frame: [not read".into());
    let e = take(&[set("mine", unread)]).unwrap_err();
    assert!(e.starts_with("mine/parts.yaml: "), "{e}");
    // A key the schema does not name.
    let e = refused("frame_lines:", "frame_line:");
    assert!(e.starts_with("base/parts.yaml: "), "{e}");
    // A selector that is not CSS, and a share that is none.
    let e = refused("footer: [footer]", "footer: ['footer >']");
    assert!(e.starts_with("parts.yaml: frame.footer: "), "{e}");
    let e = refused(
        "  - yt-animated-rolling-number",
        "  - yt-animated-rolling-number\n  - 'span >'",
    );
    assert!(e.starts_with("parts.yaml: drawn_otherwise: "), "{e}");
    let e = refused("off_site_share: 0.5", "off_site_share: 2");
    assert_eq!(
        e,
        "parts.yaml: frame.off_site_share is a share, 0 to below 1"
    );
    // A pager's word that is blank, or both the next page's and the previous page's.
    let e = refused("    nl: [volgende]", "    nl: [volgende, ' ']");
    assert_eq!(e, "parts.yaml: paging.next.nl: a blank word");
    let e = refused("    nl: [vorige]", "    nl: [vorige, Next]");
    assert_eq!(
        e,
        "parts.yaml: paging: \"next\" is both the next page's and the previous page's"
    );
}

#[test]
fn the_records_and_branding_sections_are_checked() {
    // A share that is none, and a bound of none.
    let e = refused("least_field_share: 0.1", "least_field_share: 1.5");
    assert_eq!(
        e,
        "parts.yaml: records.least_field_share is a share, 0 to 1"
    );
    let e = refused("most_colspan: 20", "most_colspan: 0");
    assert_eq!(e, "parts.yaml: records.tables.most_colspan is at least 1");
    let e = refused("most_listed: 8", "most_listed: 0");
    assert_eq!(e, "parts.yaml: branding.most_listed is at least 1");
    // A word or a tag's name blank, or not written in lower case as the page's are compared.
    let e = refused("author_labels: [by]", "author_labels: [by, ' ']");
    assert_eq!(e, "parts.yaml: records.author_labels: a blank word");
    let e = refused(
        "control_tags: [button, input,",
        "control_tags: [Button, input,",
    );
    assert_eq!(
        e,
        "parts.yaml: records.control_tags: \"Button\" is not written in lower case"
    );
    let e = refused("layout_tags: [table,", "layout_tags: [TABLE,");
    assert_eq!(
        e,
        "parts.yaml: records.tables.layout_tags: \"TABLE\" is not written in lower case"
    );
    let e = refused("cell_blocks: [div, p]", "cell_blocks: [div, '']");
    assert_eq!(e, "parts.yaml: records.tables.cell_blocks: a blank word");
    let e = refused("logo_words: [logo]", "logo_words: [Logo]");
    assert_eq!(
        e,
        "parts.yaml: branding.logo_words: \"Logo\" is not written in lower case"
    );
    // A key the section does not name.
    let e = refused("cell_blocks:", "cell_block:");
    assert!(e.starts_with("base/parts.yaml: "), "{e}");
}
