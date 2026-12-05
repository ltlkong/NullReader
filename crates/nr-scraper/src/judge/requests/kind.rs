//! What a request of a live page is for.

use http::HeaderMap;
use url::Url;

use crate::judge::seed::Prefetch;

/// What a request of a live page is for; every kind is [`RequestKind::VARIANTS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, strum::VariantArray)]
pub enum RequestKind {
    /// A document: the main frame's, or a frame's.
    Document,
    /// A script.
    Script,
    /// A style sheet.
    Style,
    /// An image.
    Image,
    /// Audio and video.
    Media,
    /// A font.
    Font,
    /// Subtitles and captions.
    TextTrack,
    /// The web app manifest.
    Manifest,
    /// What the page asks to be fetched ahead of a later need: nothing its document reads now.
    Prefetch,
    /// A data request: XHR, fetch.
    Data,
    /// A WebSocket (a protocol upgrade).
    Socket,
    /// A beacon or a report the page sends.
    Ping,
    /// Anything else, or a request whose kind the tool did not tell.
    Other,
}

/// What a URL's last extension (lowercase) says a request is for.
const EXTENSIONS: [(RequestKind, &[&str]); 5] = [
    (
        RequestKind::Image,
        &[
            "svg", "png", "jpg", "jpeg", "gif", "webp", "avif", "apng", "bmp", "ico", "jxl", "tif",
            "tiff",
        ],
    ),
    (RequestKind::Font, &["woff", "woff2", "ttf", "otf", "eot"]),
    (
        RequestKind::Media,
        &[
            "mp4", "m4v", "webm", "mov", "mkv", "avi", "ogv", "mp3", "m4a", "aac", "oga", "ogg",
            "opus", "wav", "flac", "vtt",
        ],
    ),
    (RequestKind::Script, &["js", "mjs", "cjs"]),
    (RequestKind::Style, &["css"]),
];

impl RequestKind {
    /// What the extension of `url`'s last path segment says the request is for; `None`: none it
    /// names.
    pub fn by_extension(url: &Url) -> Option<Self> {
        let extension = url
            .path_segments()
            .and_then(|mut segments| segments.next_back())
            .and_then(|last| last.rsplit_once('.'))
            .map(|(_, ext)| ext.to_ascii_lowercase())?;
        EXTENSIONS
            .iter()
            .find(|(_, group)| group.contains(&extension.as_str()))
            .map(|(kind, _)| *kind)
    }

    /// The kind of a request its tool named `self`, sent with `headers`.
    #[must_use]
    pub fn told(self, headers: &HeaderMap, prefetch: &Prefetch) -> Self {
        if self != Self::Document && prefetch.is(headers) {
            Self::Prefetch
        } else {
            self
        }
    }
}

impl Prefetch {
    /// Whether `headers` say a request is a prefetch.
    fn is(&self, headers: &HeaderMap) -> bool {
        self.says.iter().any(|(name, word)| {
            headers
                .get(name.as_str())
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.to_ascii_lowercase().contains(word.as_str()))
        }) || self
            .carries
            .iter()
            .any(|name| headers.contains_key(name.as_str()))
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/requests/kind.rs"]
mod tests;
