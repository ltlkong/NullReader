//! `media`: images, videos and audio the HTML names, in page order, using only standard attributes.

mod shape;

use html_markdown::ParsedPage;
use html_markdown::address::{address_in, srcset, web_address};
use scraper::ElementRef;
use url::Url;

pub(crate) use self::shape::MediaPart;
use self::shape::{Audio, Candidate, Image, Source, Video};
use crate::parsers::media::helpers::size::declared;
use page_reading::{is_html, is_html_named, shown_elements};

/// The media `page` shows.
pub(crate) fn of_page(page: &ParsedPage) -> MediaPart {
    let base = page.base();
    let mut part = MediaPart::default();
    for element in shown_elements(page).filter(|element| is_html(*element)) {
        match element.value().name() {
            "img" => part.images.extend(image_of(element, base)),
            "video" => part.videos.extend(video_of(element, base)),
            "audio" => part.audios.extend(audio_of(element, base)),
            _ => {}
        }
    }
    part
}

/// An `img` as the page names it; none for one naming no address (its `src` or a candidate).
fn image_of(image: ElementRef<'_>, base: &Url) -> Option<Image> {
    let url = address_in(image.value(), "src", base);
    let candidates = image_candidates(image, base);
    if url.is_none() && candidates.is_empty() {
        return None;
    }
    Some(Image {
        url: url.map(String::from),
        alt: image.attr("alt").map(str::to_string),
        title: image.attr("title").map(str::to_string),
        width: declared(image, "width"),
        height: declared(image, "height"),
        candidates,
        link: link_around(image, base),
    })
}

/// An `img`'s candidates: its `picture`'s `source`s', then its own `srcset`'s.
fn image_candidates(image: ElementRef<'_>, base: &Url) -> Vec<Candidate> {
    let picture = image
        .parent()
        .and_then(ElementRef::wrap)
        .filter(|parent| is_html_named(*parent, "picture"));
    let sources = picture
        .into_iter()
        .flat_map(|picture| picture.children().filter_map(ElementRef::wrap))
        .filter(|child| is_html_named(*child, "source"));
    let mut candidates: Vec<Candidate> = sources
        .flat_map(|source| {
            candidates_of(
                source,
                base,
                trimmed(source, "media"),
                trimmed(source, "type"),
            )
        })
        .collect();
    candidates.extend(candidates_of(image, base, None, None));
    candidates
}

/// An element's `srcset` candidates, absolute, with the media and type they are given for.
fn candidates_of(
    element: ElementRef<'_>,
    base: &Url,
    media: Option<String>,
    r#type: Option<String>,
) -> Vec<Candidate> {
    srcset::candidates(element.attr("srcset").unwrap_or(""))
        .into_iter()
        .filter_map(|candidate| {
            Some(Candidate {
                url: web_address(candidate.url, base)?.into(),
                width: candidate.width,
                density: candidate.density,
                media: media.clone(),
                r#type: r#type.clone(),
            })
        })
        .collect()
}

/// The address of the nearest link (`a` with an `href`) around an element, absolute; none for none.
fn link_around(element: ElementRef<'_>, base: &Url) -> Option<String> {
    let link = element
        .ancestors()
        .filter_map(ElementRef::wrap)
        .find(|up| is_html_named(*up, "a") && up.attr("href").is_some())?;
    address_in(link.value(), "href", base).map(String::from)
}

/// A `video` that names an address; none for one that names none.
fn video_of(video: ElementRef<'_>, base: &Url) -> Option<Video> {
    let url = address_in(video.value(), "src", base).map(String::from);
    let poster = address_in(video.value(), "poster", base).map(String::from);
    let sources = sources_of(video, base);
    if url.is_none() && poster.is_none() && sources.is_empty() {
        return None;
    }
    Some(Video {
        url,
        poster,
        title: trimmed(video, "title"),
        width: declared(video, "width"),
        height: declared(video, "height"),
        sources,
    })
}

/// An `audio` that names an address (its `src`, a source).
fn audio_of(audio: ElementRef<'_>, base: &Url) -> Option<Audio> {
    let url = address_in(audio.value(), "src", base).map(String::from);
    let sources = sources_of(audio, base);
    if url.is_none() && sources.is_empty() {
        return None;
    }
    Some(Audio {
        url,
        title: trimmed(audio, "title"),
        sources,
    })
}

/// A video's or an audio's `source` children that name an address, in page order.
fn sources_of(element: ElementRef<'_>, base: &Url) -> Vec<Source> {
    element
        .children()
        .filter_map(ElementRef::wrap)
        .filter(|child| is_html_named(*child, "source"))
        .filter_map(|source| {
            Some(Source {
                url: address_in(source.value(), "src", base)?.into(),
                r#type: trimmed(source, "type"),
            })
        })
        .collect()
}

/// An attribute as written, trimmed; none for none.
fn trimmed(element: ElementRef<'_>, name: &str) -> Option<String> {
    element.attr(name).map(|value| value.trim().to_string())
}

#[cfg(test)]
#[path = "../../../../../tests/unit/parsers/media/outputs/media/mod.rs"]
mod tests;
