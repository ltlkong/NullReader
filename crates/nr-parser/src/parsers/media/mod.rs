//! The `media` parser: the images, videos and audio a page's HTML names, in page order, by the
//! standard attributes alone.

mod shape;

use async_trait::async_trait;
use doc_markdown::ParsedPage;
use doc_markdown::address::{address_in, srcset, web_address};
use nr_shared::model::FormatSpec;
use scraper::ElementRef;
use url::Url;

use self::shape::{Audio, Candidate, Image, MediaPart, Source, Video};
use crate::parsers::page::{PAGE, page_json, page_of};
use crate::{Document, DocumentPage, Makes, Outputs, ParseError, Parser};
use page_reading::{declared_dimension, filled, is_html, is_html_named, shown_elements};

/// JSON: the images, videos and audio the page names.
pub(crate) const MEDIA: FormatSpec = FormatSpec::new("media", "json", "application/json", true);

const MAKES: &[Makes] = &[Makes {
    format: MEDIA,
    of: PAGE,
}];

pub(crate) struct MediaParser;

#[async_trait]
impl Parser for MediaParser {
    fn makes(&self) -> &'static [Makes] {
        MAKES
    }

    async fn convert(
        &self,
        _doc: Document,
        page: Option<DocumentPage>,
        out: Outputs,
    ) -> Result<(), ParseError> {
        let page = page_of(page)?;
        page_json("media", &MEDIA, &page, out, |page| {
            Ok(of_page(page.parsed()?).to_json())
        })
        .await
    }
}

/// The media `page` shows.
fn of_page(page: &ParsedPage) -> MediaPart {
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
fn image_of(image: ElementRef<'_>, base: Option<&Url>) -> Option<Image> {
    let url = address_in(image.value(), "src", base);
    let candidates = image_candidates(image, base);
    if url.is_none() && candidates.is_empty() {
        return None;
    }
    Some(Image {
        url: url.map(String::from),
        alt: image.attr("alt").map(str::to_string),
        title: image.attr("title").map(str::to_string),
        width: declared_dimension(image, "width"),
        height: declared_dimension(image, "height"),
        candidates,
        link: link_around(image, base),
    })
}

/// An `img`'s candidates: its `picture`'s `source`s', then its own `srcset`'s.
fn image_candidates(image: ElementRef<'_>, base: Option<&Url>) -> Vec<Candidate> {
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
                filled(source, "media"),
                filled(source, "type"),
            )
        })
        .collect();
    candidates.extend(candidates_of(image, base, None, None));
    candidates
}

/// An element's `srcset` candidates, absolute, with the media and type they are given for.
fn candidates_of(
    element: ElementRef<'_>,
    base: Option<&Url>,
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
fn link_around(element: ElementRef<'_>, base: Option<&Url>) -> Option<String> {
    let link = element
        .ancestors()
        .filter_map(ElementRef::wrap)
        .find(|up| is_html_named(*up, "a") && up.attr("href").is_some())?;
    address_in(link.value(), "href", base).map(String::from)
}

/// A `video` that names an address; none for one that names none.
fn video_of(video: ElementRef<'_>, base: Option<&Url>) -> Option<Video> {
    let url = address_in(video.value(), "src", base).map(String::from);
    let poster = address_in(video.value(), "poster", base).map(String::from);
    let sources = sources_of(video, base);
    if url.is_none() && poster.is_none() && sources.is_empty() {
        return None;
    }
    Some(Video {
        url,
        poster,
        title: filled(video, "title"),
        width: declared_dimension(video, "width"),
        height: declared_dimension(video, "height"),
        sources,
    })
}

/// An `audio` that names an address (its `src`, a source).
fn audio_of(audio: ElementRef<'_>, base: Option<&Url>) -> Option<Audio> {
    let url = address_in(audio.value(), "src", base).map(String::from);
    let sources = sources_of(audio, base);
    if url.is_none() && sources.is_empty() {
        return None;
    }
    Some(Audio {
        url,
        title: filled(audio, "title"),
        sources,
    })
}

/// A video's or an audio's `source` children that name an address, in page order.
fn sources_of(element: ElementRef<'_>, base: Option<&Url>) -> Vec<Source> {
    element
        .children()
        .filter_map(ElementRef::wrap)
        .filter(|child| is_html_named(*child, "source"))
        .filter_map(|source| {
            Some(Source {
                url: address_in(source.value(), "src", base)?.into(),
                r#type: filled(source, "type"),
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "../../../tests/unit/parsers/media/mod.rs"]
mod tests;
