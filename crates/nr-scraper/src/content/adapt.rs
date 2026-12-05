//! The packages that tell what bytes are, named here alone.

/// What a reply's first bytes show.
pub(super) enum Sniffed {
    /// A format their magic bytes name, by its media type.
    Format(&'static str),
    /// Text of no format their magic bytes name.
    Text,
    /// Binary of no format their magic bytes name.
    Binary,
}

/// What `first`, a reply's first bytes, show.
pub(super) fn sniffed(first: &[u8]) -> Sniffed {
    if let Some(found) = infer::get(first) {
        return Sniffed::Format(found.mime_type());
    }
    if content_inspector::inspect(first).is_text() {
        Sniffed::Text
    } else {
        Sniffed::Binary
    }
}
