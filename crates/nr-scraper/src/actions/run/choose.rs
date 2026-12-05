//! Which option of a `<select>` a program's `select` of the country means.

use super::literal;
use crate::actions::page::{Page, PageError};

/// One option: its value, its text and its `lang`.
type Opt = (String, String, String);

/// The options of the `<select>` `selector` matches.
fn options(selector: &str) -> String {
    format!(
        "(() => {{ const e = document.querySelector({}); if (!e) return null; \
         if (!(e instanceof HTMLSelectElement)) return false; \
         return [...e.options].map((o) => [o.value, o.textContent.trim(), o.lang || '']); }})()",
        literal(selector)
    )
}

/// Select the option for `country` of the `<select>` `selector` matches.
pub(super) async fn country(
    page: &dyn Page,
    selector: &str,
    country: &str,
) -> Result<(), PageError> {
    let read = page.read(&options(selector)).await?;
    let options: Vec<Opt> = match read {
        serde_json::Value::Null => {
            return Err(PageError::Misfit(format!(
                "no element matches {selector:?}"
            )));
        }
        serde_json::Value::Bool(_) => {
            return Err(PageError::Misfit(format!("{selector:?} is no select")));
        }
        other => serde_json::from_value(other)
            .map_err(|e| PageError::Tool(format!("the select's options: {e}")))?,
    };
    let chosen = choose(&options, country).ok_or_else(|| {
        PageError::Misfit(format!(
            "{selector:?} has no option for the country {country:?}"
        ))
    })?;
    page.select_option(selector, chosen).await
}

fn choose<'a>(options: &'a [Opt], country: &str) -> Option<&'a str> {
    let region = |locale: &str| {
        // A language and a region at least (de-DE, zh_Hant_TW): the last part is the region.
        let mut parts = locale.split(['-', '_']);
        parts.next().is_some()
            && parts
                .next_back()
                .is_some_and(|r| r.eq_ignore_ascii_case(country))
    };
    options
        .iter()
        .find(|(v, _, _)| v == country)
        .or_else(|| options.iter().find(|(v, _, l)| region(v) || region(l)))
        .map(|(v, _, _)| v.as_str())
}

#[cfg(test)]
#[path = "../../../tests/unit/actions/run/choose.rs"]
mod tests;
