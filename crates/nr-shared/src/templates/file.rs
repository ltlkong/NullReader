//! A page filed among its origin's templates.

use url_templates::{Template, merge, similarity};
use xxhash_rust::xxh3::xxh3_64;

use super::model::{StoredTemplate, kept_for_ms};
use super::store::{OriginTemplates, TemplateStore};
use crate::stores::BusError;

/// Where the page whose template is `page` (`url_templates::of_page`) goes among the templates
/// `held` of `origin`.
pub fn filed(origin: &str, held: &OriginTemplates, page: &Template, now_ms: u64) -> StoredTemplate {
    let into = held
        .templates
        .iter()
        .filter(|stored| stored.kept_at(now_ms))
        .filter_map(|stored| {
            let merged = merge(&stored.template, page)?;
            let alike = similarity(&stored.template.fingerprint, &page.fingerprint);
            Some((stored, merged, alike))
        })
        .max_by(|(one, _, one_alike), (other, _, other_alike)| {
            one_alike
                .total_cmp(other_alike)
                .then_with(|| other.id.cmp(&one.id))
        });
    let (id, template) = match into {
        Some((stored, merged, _)) => (stored.id.clone(), merged),
        None => (
            template_id(origin, &page.text(), held.version),
            page.clone(),
        ),
    };
    let kept = kept_for_ms(&template);
    StoredTemplate {
        id,
        forgotten_at_ms: now_ms.saturating_add(kept),
        template,
    }
}

/// A new template's id, named by its origin, the text it is added with and the version of its
/// origin's templates it is added at.
fn template_id(origin: &str, text: &str, version: u64) -> String {
    let named = format!("{origin}\t{version}\t{text}");
    format!("tpl_{:012x}", xxh3_64(named.as_bytes()) >> 16)
}

/// Files the page with template `page` on `origin` into the origin's templates as of `now_ms`
/// ([`filed`]) and returns the resulting template.
///
/// # Errors
/// When the store cannot be read or written.
pub async fn file(
    store: &dyn TemplateStore,
    origin: &str,
    page: &Template,
    now_ms: u64,
) -> Result<StoredTemplate, BusError> {
    loop {
        let held = store.read(origin).await?;
        let template = filed(origin, &held, page, now_ms);
        if store.write(origin, held.version, &template).await? {
            return Ok(template);
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/templates/file.rs"]
mod tests;
