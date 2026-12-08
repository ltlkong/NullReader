//! A parse task made of an uploaded file (`POST /v1/parse`): its kind told and its formats matched
//! to the running parsers, then made as every task is ([`RequestService::make`]), its file stored
//! before it is live.

use nr_shared::content::{Content, SNIFFED_BYTES, charset_named};
use nr_shared::http::ApiError;
use nr_shared::model::{Selectors, TaskTypeSpec, UploadSpec};
use nr_shared::registry::Snapshot;
use nr_shared::storage;
use nr_shared::tasks::UPLOAD_STEP;

use super::RequestService;
use super::capabilities;
use super::create::{Created, Live};
use super::spec::{self, Asked};
use crate::helpers::validation::ValidUpload;

impl RequestService {
    /// Make the parse task of `req`, its formats matched to the parsers `snapshot` holds.
    ///
    /// # Errors
    /// [`ApiError`]: a format no running producer makes (503 `format_unavailable`), or none of the
    /// running parsers makes of the file's kind (400 `invalid_formats`); a store not reached.
    pub(crate) async fn create_parse(
        &self,
        req: ValidUpload,
        snapshot: &Snapshot,
    ) -> Result<Created, ApiError> {
        let upload = req.file;
        let first = &upload.bytes[..upload.bytes.len().min(SNIFFED_BYTES)];
        let content = Content::of_upload(
            upload.content_type.as_deref(),
            upload.name.as_deref(),
            first,
        );
        let kind = content.kind.declared();
        let conversions = capabilities::check_file(snapshot, &kind, &req.formats)?;

        let clock = self.tasks.clock();
        let (id, now) = (clock.new_id(), clock.now_ms());
        let stored_as = content.spec();
        let file = UploadSpec {
            name: upload.name,
            kind,
            content_type: content.content_type,
            charset: upload.content_type.as_deref().and_then(charset_named),
            size: upload.bytes.len() as u64,
            storage_key: storage::key::artifact(id, UPLOAD_STEP, &stored_as),
        };
        let asked = Asked {
            type_spec: TaskTypeSpec::Parse(file.clone()),
            address: None,
            formats: req.formats,
            sync: req.sync,
            country: None,
            actions: Vec::new(),
            selectors: Selectors::new(),
            timeout_ms: req.timeout_ms,
            max_age_ms: None,
        };
        // No exit carries it: no country is served.
        let spec = spec::build(
            id,
            asked,
            now,
            &self.limits,
            &self.instance,
            |_| false,
            self.countries.default,
        );
        tracing::debug!(task_id = %id, kind = %file.kind, size = file.size, "parse task");
        let live = Live::Upload {
            file,
            bytes: upload.bytes,
            conversions,
        };
        self.make(spec, live, now).await
    }
}
