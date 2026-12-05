//! A `srcset` read by the HTML Standard's algorithm.

use html_markdown::address::srcset::candidates;

fn read(srcset: &str) -> Vec<(&str, Option<u64>, Option<f64>)> {
    candidates(srcset)
        .into_iter()
        .map(|candidate| (candidate.url, candidate.width, candidate.density))
        .collect()
}

#[test]
fn candidates_are_read_as_the_html_standard_reads_them() {
    assert_eq!(
        read(" a.jpg 1x,b.jpg 1.5x ,\tc.jpg"),
        [
            ("a.jpg", None, Some(1.0)),
            ("b.jpg", None, Some(1.5)),
            ("c.jpg", None, None)
        ]
    );
    assert_eq!(
        read("a.jpg 640w 480h, b.jpg 1280w"),
        [("a.jpg", Some(640), None), ("b.jpg", Some(1280), None)]
    );
    // Commas that end an address end its candidate; one inside it stays.
    assert_eq!(
        read("a.jpg,, data:image/png;base64,AAA= 2x"),
        [
            ("a.jpg", None, None),
            ("data:image/png;base64,AAA=", None, Some(2.0))
        ]
    );
    // A candidate whose descriptors do not parse is left out.
    assert_eq!(
        read("a 1x 2x, b 100w 2x, c 0w, d 100h, e foo, f 1.x, g (x, y) 1x, h .5x, i 1e1x"),
        [("h", None, Some(0.5)), ("i", None, Some(10.0))]
    );
}
