//! A size an element declares (`width`, `height`), as the HTML Standard reads a dimension.

use scraper::ElementRef;

/// The size an element's attribute `name` declares, px.
pub(crate) fn declared(element: ElementRef<'_>, name: &str) -> Option<u64> {
    let written = element.attr(name)?.trim();
    let whole = written.bytes().take_while(u8::is_ascii_digit).count();
    let mut rest = &written[whole..];
    if let Some(after) = rest.strip_prefix('.') {
        rest = after.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    if whole == 0 || rest.starts_with('%') {
        return None;
    }
    written[..whole].parse().ok()
}
