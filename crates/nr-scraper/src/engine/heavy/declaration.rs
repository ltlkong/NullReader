use nr_shared::model::{EngineClass, Feature, FormatSpec};

use crate::content::{CONTENT, kinds};
use nr_shared::producer::Declaration;

/// Heavy, a real browser: proxy, session (cookies, storage) and rendering, plus warm pages when
/// parking is enabled (the action verbs its pages run are the browser's: [`Declaration::acting`]).
pub(super) fn declaration(warm_pages: bool, browser: Vec<FormatSpec>) -> Declaration {
    let mut features = vec![Feature::Proxy, Feature::Session, Feature::Render];
    if warm_pages {
        features.push(Feature::WarmPages);
    }
    let mut outputs = vec![CONTENT];
    outputs.extend(browser.into_iter().filter(|f| f.format != CONTENT.format));
    Declaration::scraper(
        EngineClass::Heavy,
        features,
        kinds(EngineClass::Heavy),
        outputs,
    )
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/heavy/declaration.rs"]
mod tests;
