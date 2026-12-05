use std::sync::atomic::{AtomicBool, Ordering};

use url_templates::Template;

use super::super::{MemoryTemplateStore, file};
use super::sample::template;
use super::*;

#[test]
fn a_heard_filing_is_applied_only_as_the_next_one() {
    let mut held = OriginTemplates::default();
    let b = template("tpl_b", &[Some("b"), Some("x")], 10);
    let a = template("tpl_a", &[Some("a"), None], 20);
    let wider = template("tpl_b", &[Some("b"), None], 30);
    assert_eq!(held.apply(1, &b), Applied::Yes);
    assert_eq!(held.apply(2, &a), Applied::Yes);
    assert_eq!(held.apply(3, &wider), Applied::Yes);
    assert_eq!(
        held.templates,
        [a.clone(), wider.clone()],
        "by id, the merged one in place"
    );
    assert_eq!(held.apply(3, &a), Applied::Had);
    assert_eq!(held.apply(5, &a), Applied::Missed);
    assert_eq!(held.version, 3);
}

#[test]
fn an_origins_templates_are_gone_once_every_ones_keep_ended() {
    let mut held = OriginTemplates::default();
    assert!(!held.gone_at(u64::MAX), "nothing held, nothing gone");
    held.apply(1, &template("tpl_a", &[Some("a")], 100));
    held.apply(2, &template("tpl_b", &[None], 200));
    assert!(held.templates[0].kept_at(99) && !held.templates[0].kept_at(100));
    assert!(!held.gone_at(100), "one is still kept");
    assert!(!held.gone_at(199));
    assert!(held.gone_at(200), "the last one's keep ended");
}

/// A store on which another filer files a page of the origin between a filer's read and its first
/// write.
struct Raced {
    store: MemoryTemplateStore,
    raced: AtomicBool,
    other: Template,
}

#[async_trait]
impl TemplateStore for Raced {
    async fn read(&self, origin: &str) -> Result<OriginTemplates, BusError> {
        self.store.read(origin).await
    }

    async fn write(
        &self,
        origin: &str,
        version: u64,
        template: &StoredTemplate,
    ) -> Result<bool, BusError> {
        if !self.raced.swap(true, Ordering::SeqCst) {
            file(&self.store, origin, &self.other, 1_000).await?;
        }
        self.store.write(origin, version, template).await
    }

    fn follow(&self, shutdown: CancellationToken, hear: Hear<TemplateChange>) {
        self.store.follow(shutdown, hear);
    }
}

/// A page's own template at `address`, of the fingerprint `[1, 2, 3]`.
fn page(address: &str) -> Template {
    let shape = url_templates::AddressShape::of(&url::Url::parse(address).unwrap());
    Template {
        segments: shape.segments.into_iter().map(Some).collect(),
        names: shape.names,
        fingerprint: vec![1, 2, 3],
        pages: 1,
    }
}

#[tokio::test]
async fn a_filing_that_lost_its_race_files_again_against_what_landed() {
    let store = Raced {
        store: MemoryTemplateStore::default(),
        raced: AtomicBool::new(false),
        other: page("https://a.example/p/1"),
    };
    let origin = "https://a.example";
    let filed = file(&store, origin, &page("https://a.example/p/2"), 2_000)
        .await
        .unwrap();
    assert_eq!(
        filed.template.text(),
        "/p/{a}",
        "with the page that landed first"
    );
    let read = store.read(origin).await.unwrap();
    assert_eq!(read.version, 2, "both pages filed");
    assert_eq!(
        read.templates,
        std::slice::from_ref(&filed),
        "one template, merged"
    );
    assert_eq!(filed.template.pages, 2);
    assert_eq!(filed.forgotten_at_ms, 2_000 + super::super::MERGED_KEPT_MS);
}
