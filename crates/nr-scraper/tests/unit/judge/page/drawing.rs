use super::*;
use crate::judge::tree::packages;

fn split(list: &str) -> Vec<&str> {
    list.split(' ').filter(|s| !s.is_empty()).collect()
}

fn places(parsed: &str, drawn: &str, most: usize) -> Option<Vec<Option<usize>>> {
    aligned(&split(parsed), &split(drawn), most, true)
}

/// [`places`] of a parse of the page's first part alone.
fn places_of_start(parsed: &str, drawn: &str, most: usize) -> Option<Vec<Option<usize>>> {
    aligned(&split(parsed), &split(drawn), most, false)
}

#[test]
fn lists_alike_line_up_place_by_place() {
    assert_eq!(
        places("body div p", "body div p", 0),
        Some(vec![Some(0), Some(1), Some(2)])
    );
    assert_eq!(places("", "", 0), Some(vec![]));
}

#[test]
fn an_entry_one_list_holds_and_the_other_does_not_has_no_place() {
    // The parse holds a `tbody` the page did not.
    assert_eq!(
        places("body table tbody tr td p", "body table tr td p", 5),
        Some(vec![Some(0), Some(1), None, Some(2), Some(3), Some(4)])
    );
    // The page held a `div` the parse does not.
    assert_eq!(
        places("body p a", "body p div a", 5),
        Some(vec![Some(0), Some(1), Some(3)])
    );
    // One in place of another, at the start, in the middle and at the end.
    assert_eq!(
        places("x div p span a", "y div em span b", 9),
        Some(vec![None, Some(1), None, Some(3), None])
    );
    assert_eq!(places("body", "", 5), Some(vec![None]));
    assert_eq!(places("", "body div", 5), Some(vec![]));
}

#[test]
fn lists_too_far_apart_do_not_line_up() {
    assert_eq!(
        places("body table tbody tr td p", "body table tr td p", 0),
        None
    );
    assert_eq!(places("a b c d", "e f g h", 7), None);
    assert!(places("a b c d", "e f g h", 8).is_some());
}

#[test]
fn many_edits_line_up_as_the_longest_common_subsequence() {
    let parsed = "body a b c a b b a div p p span";
    let drawn = "body c b a b a c div p span span";
    let lined = places(parsed, drawn, 100).unwrap();
    let (parsed, drawn): (Vec<&str>, Vec<&str>) =
        (parsed.split(' ').collect(), drawn.split(' ').collect());
    let mut last = None;
    let mut common = 0;
    for (at, place) in lined.iter().enumerate() {
        let Some(place) = place else { continue };
        assert_eq!(parsed[at], drawn[*place], "alike entries only");
        assert!(last < Some(*place), "in order");
        last = Some(*place);
        common += 1;
    }
    assert_eq!(common, 8, "body, b a b a, div p span");
}

/// The names of the elements of `html` the drawing says are not drawn; why the drawing cannot be
/// read.
fn undrawn_in(html: &str, elements: &str, runs: &[u32]) -> Result<Vec<String>, String> {
    undrawn_in_part(html, true, elements, runs)
}

/// [`undrawn_in`] of `html`, all of the page (`whole`) or its first part.
fn undrawn_in_part(
    html: &str,
    whole: bool,
    elements: &str,
    runs: &[u32],
) -> Result<Vec<String>, String> {
    let tree = packages().tree.parse(html);
    let drawing = Drawing {
        elements: elements.into(),
        undrawn: runs.into(),
    };
    let flags = undrawn(tree.as_ref(), &drawing, whole)?;
    Ok((0..tree.len() as NodeId)
        .filter(|n| flags[*n as usize])
        .map(|n| tree.name(n).to_string())
        .collect())
}

#[test]
fn the_elements_a_drawing_names_are_not_drawn() {
    let page = "<html><head><title>t</title></head><body><div><p>a</p><span>b</span></div>\
                <template><i>kept</i></template><footer>c</footer></body></html>";
    let elements = "body div p span template footer";
    assert_eq!(undrawn_in(page, elements, &[]), Ok(vec![]));
    assert_eq!(
        undrawn_in(page, elements, &[1, 3, 5, 6]),
        Ok(vec!["div".into(), "p".into(), "footer".into()]),
        "runs of places; a kept template's content is not listed"
    );
}

#[test]
fn runs_not_of_the_drawings_own_elements_are_not_read() {
    let page = "<body><div><p>a</p></div></body>";
    let elements = "body div p";
    let past = undrawn_in(page, elements, &[2, 9]).unwrap_err();
    assert!(past.contains("2..9 is not of its 3 elements"), "{past}");
    let backwards = undrawn_in(page, elements, &[2, 1]).unwrap_err();
    assert!(backwards.contains("2..1"), "{backwards}");
    let odd = undrawn_in(page, elements, &[1, 2, 2]).unwrap_err();
    assert!(odd.contains("3 numbers, not pairs"), "{odd}");
}

#[test]
fn an_element_only_the_parse_holds_is_drawn_as_its_parent_is() {
    // The page's script built a table with no body; the parser adds one.
    let page = "<body><table><tr><td>a</td></tr></table><p>b</p></body>";
    assert_eq!(
        undrawn_in(page, "body table tr td p", &[1, 4]),
        Ok(vec![
            "table".into(),
            "tbody".into(),
            "tr".into(),
            "td".into()
        ])
    );
    assert_eq!(
        undrawn_in(page, "body table tr td p", &[4, 5]),
        Ok(vec!["p".into()])
    );
}

#[test]
fn a_drawing_of_another_page_is_not_read() {
    let page = format!("<body>{}</body>", "<p>a</p>".repeat(MOST_EDITS));
    let other = format!("body{}", " div".repeat(MOST_EDITS));
    let why = undrawn_in(&page, &other, &[0, 5]).unwrap_err();
    assert!(
        why.contains(&format!("differ by more than {MOST_EDITS}")),
        "{why}"
    );
}

#[test]
fn a_parse_of_the_pages_first_part_lines_up_with_the_drawings_first_elements() {
    // The drawing names the elements past the part parsed: no edits.
    assert_eq!(
        places_of_start("body div p", "body div p span a", 0),
        Some(vec![Some(0), Some(1), Some(2)])
    );
    assert_eq!(places_of_start("", "body div", 0), Some(vec![]));
    // An element the parser made, and one the page held that the parse does not, within the part
    // parsed.
    assert_eq!(
        places_of_start("body table tbody tr p", "body table tr td p span em", 3),
        Some(vec![Some(0), Some(1), None, Some(2), Some(4)])
    );
    // A whole parse is lined up with all of the drawing.
    assert_eq!(places("body div p", "body div p span a", 1), None);
    // A part parsed that the drawing's start is not.
    assert_eq!(places_of_start("a b c d", "e f g h i j", 3), None);
    assert_eq!(
        places_of_start("a b c d", "e f g h i j", 4),
        Some(vec![None; 4])
    );
}

/// A page longer than the judge reads.
#[test]
fn a_drawing_of_a_page_past_the_part_parsed_is_read_for_that_part() {
    let first = format!("<body><div>a</div>{}", "<p>b</p>".repeat(10));
    let elements = format!(
        "body div{}{}",
        " p".repeat(10),
        " span".repeat(MOST_EDITS + 1)
    );
    // The `div` and the last `span` not drawn.
    let runs = [1, 2, 12 + MOST_EDITS as u32, 13 + MOST_EDITS as u32];
    assert_eq!(
        undrawn_in_part(&first, false, &elements, &runs),
        Ok(vec!["div".into()])
    );
    // Read as all of the page, it is not the drawing's.
    let why = undrawn_in(&first, &elements, &runs).unwrap_err();
    assert!(
        why.contains(&format!("differ by more than {MOST_EDITS}")),
        "{why}"
    );
    // A drawing whose first elements are another page's is not read.
    let first = format!("<body>{}", "<p>b</p>".repeat(MOST_EDITS + 1));
    let other = format!("body{}", " section".repeat(2 * MOST_EDITS));
    let why = undrawn_in_part(&first, false, &other, &[]).unwrap_err();
    assert!(why.contains("of the page's first part"), "{why}");
}
