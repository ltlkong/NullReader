//! The `media` output's shape (JSON).

use serde::Serialize;

/// The `media` output.
#[derive(Debug, Default, Serialize)]
pub(crate) struct MediaPart {
    pub images: Vec<Image>,
    pub videos: Vec<Video>,
    pub audios: Vec<Audio>,
}

/// An image (`img`) that names an address.
#[derive(Debug, Serialize)]
pub(crate) struct Image {
    /// Its `src`, absolute; none when it has only a `srcset`.
    pub url: Option<String>,
    /// Its `alt` as written: empty for an image the page marks as decoration; none for none.
    pub alt: Option<String>,
    pub title: Option<String>,
    /// Its declared width, px; none for none or a percentage.
    pub width: Option<u64>,
    /// Its declared height, px; none for none or a percentage.
    pub height: Option<u64>,
    /// Its `picture`'s `source`s' candidates, then its own `srcset`'s.
    pub candidates: Vec<Candidate>,
    /// The address of the link around it, absolute.
    pub link: Option<String>,
}

/// One address an image may be shown from, of a `srcset` (an `img`'s, or a `picture` `source`'s).
#[derive(Debug, Serialize)]
pub(crate) struct Candidate {
    pub url: String,
    /// Its width descriptor (`640w`), px.
    pub width: Option<u64>,
    /// Its density descriptor (`2x`).
    pub density: Option<f64>,
    /// The media condition of its `picture` `source`; none for the `img`'s own.
    pub media: Option<String>,
    /// The type its `picture` `source` declares.
    pub r#type: Option<String>,
}

/// A video that names an address.
#[derive(Debug, Serialize)]
pub(crate) struct Video {
    /// Its `src`, absolute; none when it names its sources in `source` elements.
    pub url: Option<String>,
    pub poster: Option<String>,
    pub title: Option<String>,
    pub width: Option<u64>,
    pub height: Option<u64>,
    pub sources: Vec<Source>,
}

/// An audio that names an address.
#[derive(Debug, Serialize)]
pub(crate) struct Audio {
    pub url: Option<String>,
    pub title: Option<String>,
    pub sources: Vec<Source>,
}

/// A video's or an audio's other source (a `source` element).
#[derive(Debug, Serialize)]
pub(crate) struct Source {
    pub url: String,
    pub r#type: Option<String>,
}

impl MediaPart {
    pub(crate) fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("the media output is JSON")
    }
}
