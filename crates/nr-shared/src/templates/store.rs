//! Where the templates are stored, as an interface, and what is held of an origin's. The storage
//! layer's ([`crate::valkey::ValkeyTemplateStore`]) is the implementation in use.

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::model::StoredTemplate;
use crate::held::Weigh;
use crate::stores::{BusError, Hear};

/// The field of an origin's templates hash that holds its version; no template id.
pub const VERSION_FIELD: &str = "v";

/// The templates of one origin.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OriginTemplates {
    /// How many pages were filed: what a write names to say what it decided on.
    pub version: u64,
    /// By id.
    pub templates: Vec<StoredTemplate>,
}

/// What an origin's templates weigh as held.
impl Weigh for OriginTemplates {
    fn heap(&self) -> usize {
        self.templates.heap()
    }
}

/// What applying a heard write to held templates found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    /// It was the next write: applied.
    Yes,
    /// Already in what is held (that was read after the write).
    Had,
    /// A write before it was missed: what is held is not the origin's templates any more.
    Missed,
}

impl OriginTemplates {
    /// A filing heard: `written` was put, which made the version `version`.
    pub fn apply(&mut self, version: u64, written: &StoredTemplate) -> Applied {
        if version <= self.version {
            return Applied::Had;
        }
        if version != self.version + 1 {
            return Applied::Missed;
        }
        self.version = version;
        match self.templates.binary_search_by(|t| t.id.cmp(&written.id)) {
            Ok(at) => self.templates[at] = written.clone(),
            Err(at) => self.templates.insert(at, written.clone()),
        }
        Applied::Yes
    }

    /// Whether they are all gone at `now_ms`: some were held, and every one's keep ended.
    pub fn gone_at(&self, now_ms: u64) -> bool {
        !self.templates.is_empty()
            && self
                .templates
                .iter()
                .all(|template| !template.kept_at(now_ms))
    }
}

/// What the store's followers hear.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateChange {
    /// The origin.
    pub origin: String,
    /// The version the filing made.
    pub version: u64,
    /// The template written: the one the page went into.
    pub template: StoredTemplate,
}

/// Where each origin's templates are stored, and what the store's followers hear
/// ([`TemplateChange`]).
#[async_trait]
pub trait TemplateStore: Send + Sync {
    /// The origin's templates, in one read.
    async fn read(&self, origin: &str) -> Result<OriginTemplates, BusError>;

    /// Write `template` if the origin's templates are still at `version`, kept until its
    /// `forgotten_at_ms`, in one atomic step that says what it wrote.
    async fn write(
        &self,
        origin: &str,
        version: u64,
        template: &StoredTemplate,
    ) -> Result<bool, BusError>;

    /// Tell `hear` every filing, in order, until `shutdown`.
    fn follow(&self, shutdown: CancellationToken, hear: Hear<TemplateChange>);
}

#[cfg(test)]
#[path = "../../tests/support/templates/store.rs"]
pub(crate) mod sample;
#[cfg(test)]
#[path = "../../tests/unit/templates/store.rs"]
mod tests;
