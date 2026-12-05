use url_templates::Template;

use super::*;

/// A stored template of `segments` (`None`: a wildcard) whose fingerprint is `[1, 2, 3]`, kept
/// until `forgotten_at_ms`.
pub(crate) fn template(
    id: &str,
    segments: &[Option<&str>],
    forgotten_at_ms: u64,
) -> StoredTemplate {
    StoredTemplate {
        id: id.into(),
        template: Template {
            segments: segments.iter().map(|s| s.map(str::to_owned)).collect(),
            names: Vec::new(),
            fingerprint: vec![1, 2, 3],
            pages: 2,
        },
        forgotten_at_ms,
    }
}
