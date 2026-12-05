//! Where what a page teaches of its selectors is kept on its site: its place.

use url::Url;
use url_templates::AddressShape;

use crate::Asked;

/// The places a page's element traces are kept at, the first written, a later one read when the
/// first keeps none of a selector's fields.
pub(crate) fn places_of(asked: &Asked) -> Option<Vec<String>> {
    let url = Url::parse(&asked.url).ok()?;
    let shape = AddressShape::of(&url).text();
    Some(asked.site.template.iter().cloned().chain([shape]).collect())
}
