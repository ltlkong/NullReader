//! `html`: the document with everything that is not content removed, written in UTF-8. The rules
//! here are applied by the shared tokenizer pass.

/// The charset the output is written in, which a `<meta charset>` of the document declares in it.
pub(crate) const CHARSET: &str = "utf-8";

/// What a `<meta http-equiv="Content-Type">` of the document declares in the output.
pub(crate) const CONTENT_TYPE: &str = "text/html; charset=utf-8";

/// Whether a `<meta>`'s `http-equiv` declares the document's content type (and with it its
/// charset).
pub(crate) fn is_content_type(http_equiv: &str) -> bool {
    http_equiv.trim().eq_ignore_ascii_case("content-type")
}

/// Elements dropped together with their content.
pub(crate) fn is_removed(tag: &str) -> bool {
    matches!(
        tag,
        "script" | "style" | "noscript" | "iframe" | "object" | "embed"
    )
}

/// Attributes that carry behaviour or presentation rather than content.
pub(crate) fn is_stripped_attribute(name: &str) -> bool {
    name == "style" || name.starts_with("on") || name == "nonce" || name == "integrity"
}

/// `<link>` elements worth keeping (canonical, alternate...) vs. those that only pull in styling or
/// preload resources.
pub(crate) fn is_removed_link_rel(rel: &str) -> bool {
    rel.split_ascii_whitespace().any(|r| {
        matches!(
            r.to_ascii_lowercase().as_str(),
            "stylesheet" | "preload" | "prefetch" | "preconnect" | "dns-prefetch" | "modulepreload"
        )
    })
}
