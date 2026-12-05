//! What a request's selectors may be, checked before a task is made of them, whatever its formats.

use nr_shared::model::{Action, MAX_TEXT_LEN, Query, Selector, Selectors};

/// A request names at most this many selectors.
pub(crate) const MAX_SELECTORS: usize = 100;
/// A selector's name is at most this many characters long.
pub(crate) const MAX_NAME_CHARS: usize = 100;
/// The attribute a selector reads is named in at most this many characters.
pub(crate) const MAX_ATTRIBUTE_CHARS: usize = 100;

/// A request's selectors, when it gives any.
pub(crate) fn check(selectors: &Selectors, actions: &[Action]) -> Result<(), String> {
    if selectors.len() > MAX_SELECTORS {
        return Err(format!(
            "at most {MAX_SELECTORS} selectors are allowed (got {})",
            selectors.len()
        ));
    }
    for (name, selector) in selectors {
        let chars = name.chars().count();
        if chars == 0 || chars > MAX_NAME_CHARS {
            return Err(format!(
                "a selector's name is 1 to {MAX_NAME_CHARS} characters (got {chars})"
            ));
        }
        one(selector).map_err(|why| format!("selector {name:?}: {why}"))?;
        if let Some(capture) = &selector.capture {
            let taken = actions
                .iter()
                .any(|action| matches!(action, Action::Capture { name } if name == capture));
            if !taken {
                return Err(format!(
                    "selector {name:?}: the request's actions take no capture {capture:?}"
                ));
            }
        }
    }
    for action in actions {
        if let Action::Capture { name } = action {
            let read = selectors
                .values()
                .any(|selector| selector.capture.as_ref() == Some(name));
            if !read {
                return Err(format!("no selector reads the capture {name:?}"));
            }
        }
    }
    Ok(())
}

/// One selector: a CSS selector that compiles or an XPath 1.0 expression that parses, one of them,
/// not empty and no longer than [`MAX_TEXT_LEN`].
fn one(selector: &Selector) -> Result<(), String> {
    let query = selector
        .query()
        .ok_or("a css selector or an xpath, one of them")?;
    let (what, text) = match query {
        Query::Css(css) => ("css", css),
        Query::XPath(xpath) => ("xpath", xpath),
    };
    if text.trim().is_empty() {
        return Err(format!("{what} is empty"));
    }
    if text.len() > MAX_TEXT_LEN {
        return Err(format!("{what} is longer than {MAX_TEXT_LEN} bytes"));
    }
    match query {
        Query::Css(css) => {
            scraper::Selector::parse(css)
                .map_err(|err| format!("css is no CSS selector: {err}"))?;
        }
        Query::XPath(xpath) => {
            parsec_xpath::XPath::new(xpath)
                .map_err(|err| format!("xpath is no XPath 1.0 expression: {}", err.reason))?;
        }
    }
    if let Some(attribute) = &selector.attribute {
        let chars = attribute.chars().count();
        if chars == 0 || chars > MAX_ATTRIBUTE_CHARS {
            return Err(format!(
                "attribute is named in 1 to {MAX_ATTRIBUTE_CHARS} characters (got {chars})"
            ));
        }
        if selector.html {
            return Err("attribute or html, not both".into());
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/helpers/selectors.rs"]
mod tests;
