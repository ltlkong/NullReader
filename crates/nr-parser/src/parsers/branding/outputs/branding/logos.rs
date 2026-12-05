//! Logo candidates: from markup, the site's JSON-LD nodes, link icons and Open Graph images, each
//! with where and why it was found.

use std::collections::HashSet;

use html_markdown::Colour;
use nr_shared::site::same_site;
use scraper::{ElementRef, Html};
use serde_json::Value;
use url::Url;

use super::head::Head;
use super::shape::Logo;
use super::site_nodes::{SiteNode, texts_of};
use html_markdown::address::{image_address, web_address};
use page_reading::{collapsed, elements, is_html_named};

const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

/// The largest inline logo (svg markup or `data:` image) kept as is.
const LOGO_MARKUP_MOST_BYTES: usize = 32 * 1024;

/// The attributes an element or its link is marked as a logo in.
const MARKED_ATTRIBUTES: [&str; 5] = ["alt", "class", "id", "aria-label", "title"];

/// The elements a banner in one of is a section's, not the page's.
const SECTIONS: [&str; 4] = ["article", "aside", "main", "section"];

/// The candidates for the site's logo on `html`, the page at `page`, in this order.
pub(super) fn of_page(
    html: &Html,
    page: &Url,
    head: &Head,
    site_nodes: &[SiteNode<'_>],
    site_names: &HashSet<String>,
) -> Vec<Logo> {
    let mut logos = markup_logos(html, page, &head.base, site_names);
    logos.extend(json_ld_logos(site_nodes, &head.base));
    logos.extend(link_icons(head));
    logos.extend(open_graph_images(head));
    logos
}

/// A logo with nothing declared of it but where it was found and why.
fn found(source: &'static str, evidence: &str, url: Option<String>) -> Logo {
    Logo {
        source,
        evidence: evidence.to_string(),
        url,
        markup: None,
        alt: None,
        width: None,
        height: None,
        sizes: None,
        kind: None,
        color: None,
    }
}

/// Where a picture stands.
struct Placement<'a> {
    in_banner: bool,
    in_home_link: bool,
    /// The link nearest around it.
    link: Option<ElementRef<'a>>,
}

/// The logos the page's markup shows, in page order.
fn markup_logos(html: &Html, page: &Url, base: &Url, site_names: &HashSet<String>) -> Vec<Logo> {
    // A page has a banner or two: they are kept in a list.
    let mut banners: Vec<ElementRef<'_>> = Vec::new();
    let mut home_link: Option<ElementRef<'_>> = None;
    for element in elements(html.root_element()) {
        if is_banner(element) {
            banners.push(element);
        }
        if home_link.is_none() && is_home_link(element, base, page) {
            home_link = Some(element);
        }
    }
    let mut logos = Vec::new();
    if banners.is_empty() && home_link.is_none() {
        return logos;
    }
    let mut seen: HashSet<String> = HashSet::new();
    for picture in elements(html.root_element()).filter(|element| is_picture(*element)) {
        let placement = placement_of(picture, &banners, home_link);
        if !placement.in_banner && !placement.in_home_link {
            continue;
        }
        let Some(evidence) = evidence_of(picture, &placement, base, site_names) else {
            continue;
        };
        let source = if placement.in_banner {
            "header"
        } else {
            "home-link"
        };
        let logo = logo_of(picture, source, evidence, base);
        if let Some(key) = logo.url.as_ref().or(logo.markup.as_ref())
            && !seen.insert(key.clone())
        {
            continue;
        }
        logos.push(logo);
    }
    logos
}

/// Whether an element is the page's banner.
fn is_banner(element: ElementRef<'_>) -> bool {
    let tag = element.value().name();
    let role = element.attr("role");
    if tag == "nav" || role == Some("navigation") || role == Some("contentinfo") {
        return false;
    }
    let in_section = element
        .ancestors()
        .filter_map(ElementRef::wrap)
        .any(|up| SECTIONS.contains(&up.value().name()));
    !in_section && tag != "footer" && (tag == "header" || role == Some("banner"))
}

/// Whether an element is a link to the root (`/`) of the page's site, however it is written.
fn is_home_link(element: ElementRef<'_>, base: &Url, page: &Url) -> bool {
    is_html_named(element, "a")
        && element
            .attr("href")
            .and_then(|href| web_address(href, base))
            .is_some_and(|address| same_site(&address, page) && address.path() == "/")
}

/// Whether an element is an image or an inline drawing (not one inside another drawing).
fn is_picture(element: ElementRef<'_>) -> bool {
    is_html_named(element, "img")
        || (is_svg(element, "svg")
            && !element
                .ancestors()
                .filter_map(ElementRef::wrap)
                .any(|up| up.value().name() == "svg"))
}

/// Where a picture stands, by the elements around it.
fn placement_of<'a>(
    picture: ElementRef<'a>,
    banners: &[ElementRef<'a>],
    home_link: Option<ElementRef<'a>>,
) -> Placement<'a> {
    let mut placement = Placement {
        in_banner: false,
        in_home_link: false,
        link: None,
    };
    for up in picture.ancestors().filter_map(ElementRef::wrap) {
        placement.in_banner |= banners.contains(&up);
        placement.in_home_link |= Some(up) == home_link;
        if placement.link.is_none() && is_html_named(up, "a") {
            placement.link = Some(up);
        }
    }
    placement
}

/// Whether `logo` is written in a text, in any case.
fn names_logo(text: &str) -> bool {
    text.to_lowercase().contains("logo")
}

/// Whether `logo` marks an element in one of [`MARKED_ATTRIBUTES`].
fn is_marked(element: ElementRef<'_>) -> bool {
    MARKED_ATTRIBUTES
        .iter()
        .any(|name| element.attr(name).is_some_and(names_logo))
}

/// An svg's own `<title>` texts, joined; empty for none.
fn svg_title_of(svg: ElementRef<'_>) -> String {
    svg.children()
        .filter_map(ElementRef::wrap)
        .filter(|child| child.value().name() == "title")
        .map(|title| collapsed(title.text()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Why a picture is the logo, the strongest reason; none when nothing says it is.
fn evidence_of(
    picture: ElementRef<'_>,
    placement: &Placement<'_>,
    base: &Url,
    site_names: &HashSet<String>,
) -> Option<&'static str> {
    if is_marked(picture)
        || names_logo(&svg_title_of(picture))
        || placement.link.is_some_and(is_marked)
    {
        return Some("logo marked");
    }
    let src = picture
        .attr("src")
        .map(str::trim)
        .filter(|src| !src.is_empty())
        .and_then(|src| web_address(src, base));
    if let Some(src) = src {
        let query = src.query().map_or_default(|query| format!("?{query}"));
        if names_logo(&format!("{}{query}", src.path())) {
            return Some("logo in file name");
        }
    }
    let alt = picture.attr("alt").unwrap_or("").trim().to_lowercase();
    if site_names.contains(&alt) {
        return Some("alt is site name");
    }
    placement.in_home_link.then_some("in home link")
}

/// What the markup says of a picture taken for the logo.
fn logo_of(picture: ElementRef<'_>, source: &'static str, evidence: &str, base: &Url) -> Logo {
    let is_svg = picture.value().name() == "svg";
    let alt = picture
        .attr("alt")
        .or_else(|| picture.attr("aria-label").filter(|_| is_svg))
        .map(str::to_string);
    Logo {
        source,
        evidence: evidence.to_string(),
        url: if is_svg {
            None
        } else {
            image_url_of(picture, base)
        },
        markup: is_svg
            .then(|| picture.html())
            .filter(|markup| markup.len() <= LOGO_MARKUP_MOST_BYTES),
        alt,
        width: declared_size_of(picture.attr("width")),
        height: declared_size_of(picture.attr("height")),
        sizes: None,
        kind: is_svg.then(|| "image/svg+xml".to_string()),
        color: None,
    }
}

/// An image's address, as every reader reads one, else the `data:` image its `src` writes, of at
/// most [`LOGO_MARKUP_MOST_BYTES`].
fn image_url_of(image: ElementRef<'_>, base: &Url) -> Option<String> {
    if let Some(address) = image_address(image.value(), base) {
        return Some(address.to_string());
    }
    let written = image.attr("src").unwrap_or("").trim();
    (written.starts_with("data:image/") && written.len() <= LOGO_MARKUP_MOST_BYTES)
        .then(|| written.to_string())
}

/// A declared size (`width`, `height`), px, as the HTML Standard reads a dimension.
fn declared_size_of(written: Option<&str>) -> Option<u64> {
    let written = written?.trim();
    let digits = written.len()
        - written
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .len();
    let rest = &written[digits..];
    let fraction = rest.strip_prefix('.').map_or(rest, |after| {
        after.trim_start_matches(|c: char| c.is_ascii_digit())
    });
    if digits == 0 || fraction.starts_with('%') {
        return None;
    }
    written[..digits].parse().ok()
}

/// A declared whole number: a JSON number that is one, or a text of digits alone.
fn declared_number_of(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::Number(number) => number.as_u64().or_else(|| {
            number
                .as_f64()
                .filter(|float| float.fract() == 0.0 && *float >= 0.0 && *float <= u64::MAX as f64)
                .map(|float| float as u64)
        }),
        Value::String(text) => declared_digits(text),
        _ => None,
    }
}

/// A whole number a page writes in text (`"600"`): digits alone, white space around them.
fn declared_digits(text: &str) -> Option<u64> {
    let text = text.trim();
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// The logos the site's JSON-LD nodes declare, each address once.
fn json_ld_logos(site_nodes: &[SiteNode<'_>], base: &Url) -> Vec<Logo> {
    let mut logos: Vec<Logo> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for SiteNode { role, node } in site_nodes {
        let declared: &[Value] = match node.get("logo") {
            Some(Value::Array(logos)) => logos,
            Some(logo) => std::slice::from_ref(logo),
            None => &[],
        };
        for logo in declared {
            let (url, width, height, kind) = match logo {
                Value::Object(image) => {
                    let url = image
                        .get("url")
                        .filter(|url| !url.is_null())
                        .or_else(|| image.get("contentUrl"));
                    (
                        url,
                        declared_number_of(image.get("width")),
                        declared_number_of(image.get("height")),
                        texts_of(image.get("encodingFormat")).into_iter().next(),
                    )
                }
                written => (Some(written), None, None, None),
            };
            let Some(url) = texts_of(url)
                .first()
                .and_then(|written| web_address(written, base))
            else {
                continue;
            };
            if !seen.insert(url.to_string()) {
                continue;
            }
            logos.push(Logo {
                width,
                height,
                kind,
                ..found("json-ld", role.name(), Some(url.to_string()))
            });
        }
    }
    logos
}

/// The icons the page's `<link>`s name, a mask icon with its colour.
fn link_icons(head: &Head) -> impl Iterator<Item = Logo> + '_ {
    head.icons.iter().map(|icon| Logo {
        sizes: icon.sizes.clone(),
        kind: icon.kind.clone(),
        color: icon
            .color
            .as_deref()
            .and_then(Colour::parse)
            .map(|colour| colour.hex()),
        ..found("link-icon", &icon.rel, Some(icon.url.to_string()))
    })
}

/// The page's Open Graph images, absolute, each with its declared width, height, type and alt where
/// the page declares one of each per image.
fn open_graph_images(head: &Head) -> impl Iterator<Item = Logo> + '_ {
    let declared = head.open_graph("og:image");
    let images = if declared.is_empty() {
        head.open_graph("og:image:url")
    } else {
        declared
    };
    let count = images.len();
    images
        .into_iter()
        .enumerate()
        .filter_map(move |(at, written)| {
            let url = web_address(written, &head.base)?;
            let declared = |name| of_image(head, name, count, at);
            Some(Logo {
                width: declared("og:image:width").and_then(declared_digits),
                height: declared("og:image:height").and_then(declared_digits),
                kind: declared("og:image:type").map(str::to_string),
                alt: declared("og:image:alt").map(str::to_string),
                ..found("og:image", "og:image", Some(url.to_string()))
            })
        })
}

/// The value of the Open Graph property `name` of the image at `at` of `images`.
fn of_image<'h>(head: &'h Head, name: &'h str, images: usize, at: usize) -> Option<&'h str> {
    let values = head.open_graph(name);
    if values.len() != images {
        return None;
    }
    values.get(at).copied()
}

/// Whether an element is SVG's `tag`.
fn is_svg(element: ElementRef<'_>, tag: &str) -> bool {
    let namespace: &str = &element.value().name.ns;
    namespace == SVG_NAMESPACE && element.value().name() == tag
}
