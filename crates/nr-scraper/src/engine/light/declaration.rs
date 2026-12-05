use nr_shared::model::{EngineClass, Feature, Verb};
use nr_shared::producer::Declaration;

/// Light, plain HTTP: proxy, session cookies and warm pages always.
pub(super) fn declaration(renders: Option<&[Verb]>) -> Declaration {
    let mut features = vec![Feature::Proxy, Feature::Session, Feature::WarmPages];
    if renders.is_some() {
        features.push(Feature::Render);
    }
    let acts: Vec<Verb> = renders
        .unwrap_or_default()
        .iter()
        .copied()
        .filter(|v| !matches!(v, Verb::Reload | Verb::Visit))
        .collect();
    Declaration::scraper(
        EngineClass::Light,
        features,
        crate::content::kinds(EngineClass::Light),
        vec![crate::content::CONTENT],
    )
    .acting(&acts)
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/light/declaration.rs"]
mod tests;
