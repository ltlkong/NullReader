//! A template as stored, and how long it is kept.

use std::borrow::Borrow;

use serde::{Deserialize, Serialize};
use url_templates::Template;

use crate::held::Weigh;
use crate::time::DAY_MS;

/// How long (ms) a single-page template (no wildcard) is kept after its last filing.
pub const ONE_PAGE_KEPT_MS: u64 = DAY_MS;

/// How long (ms) a merged template (with a wildcard) is kept after its last filing.
pub const MERGED_KEPT_MS: u64 = 7 * DAY_MS;

/// How long (ms) `template` is kept after a page was filed into it.
pub fn kept_for_ms(template: &Template) -> u64 {
    if template.has_wildcard() {
        MERGED_KEPT_MS
    } else {
        ONE_PAGE_KEPT_MS
    }
}

/// A template of an origin as stored ([`crate::templates`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredTemplate {
    /// `tpl_` and a digest of the text it was added with and the version of its origin's templates
    /// it was added at, kept as pages merge into it.
    pub id: String,
    /// The template: its segments, parameter names, fingerprint and pages.
    #[serde(with = "TemplateAsStored")]
    pub template: Template,
    /// When it is forgotten (unix ms): [`kept_for`] after a page was last filed into it.
    #[serde(rename = "until_ms")]
    pub forgotten_at_ms: u64,
}

impl StoredTemplate {
    /// Whether it is still kept at `now_ms`.
    pub fn kept_at(&self, now_ms: u64) -> bool {
        self.forgotten_at_ms > now_ms
    }
}

/// What `url_templates::match_of` reads of it.
impl Borrow<Template> for StoredTemplate {
    fn borrow(&self) -> &Template {
        &self.template
    }
}

/// A template as its JSON holds it.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Template")]
struct TemplateAsStored {
    segments: Vec<Option<String>>,
    names: Vec<String>,
    fingerprint: Vec<u32>,
    pages: u64,
}

/// What a stored template weighs as held.
impl Weigh for StoredTemplate {
    fn heap(&self) -> usize {
        self.id.heap()
            + self.template.segments.heap()
            + self.template.names.heap()
            + self.template.fingerprint.heap()
    }
}
