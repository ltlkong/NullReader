use super::*;

#[test]
fn collapses_whitespace_and_separates_blocks() {
    let mut w = TextWriter::default();
    w.block(Block::Paragraph);
    w.text("  Hello \n   world ", true);
    w.block(Block::Paragraph);
    w.block(Block::Line);
    w.text("a &amp; b", true);
    assert_eq!(w.finish(), "Hello world\n\na & b\n");
}

#[test]
fn joins_entity_split_across_chunks() {
    let mut w = TextWriter::default();
    w.text("fish &am", false);
    w.text("p; chips", true);
    assert_eq!(w.finish(), "fish & chips\n");
}

#[test]
fn decodes_a_named_entity_outside_the_old_table_split_across_chunks() {
    let mut w = TextWriter::default();
    w.text("caf&eac", false);
    w.text("ute; &uuml;ber", true);
    assert_eq!(w.finish(), "caf\u{e9} \u{fc}ber\n");
}
