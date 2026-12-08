//! What the running system can do now, from the registry snapshot.

use nr_shared::api::{CapabilitiesView, LimitsView, ParserView, ScraperView};
use nr_shared::model::{ContentKind, Format, Verb};
use nr_shared::producer::Conversion;
use nr_shared::producer::Declaration;
use nr_shared::registry::{Needs, Snapshot};

use crate::helpers::actions::MAX_ACTIONS;
use crate::helpers::validation::Limits;
use crate::services::planning::Rungs;
use nr_shared::http::ApiError;

/// Who makes each of `formats` of an uploaded file of kind `kind`: the running parsers' shares.
///
/// # Errors
/// [`ApiError`]: 503 `format_unavailable` for a format no running producer makes at all, as a
/// scrape's; 400 `invalid_formats` for one no running parser makes of a file of that kind.
pub(crate) fn check_file(
    snapshot: &Snapshot,
    kind: &ContentKind,
    formats: &[Format],
) -> Result<Vec<Conversion>, ApiError> {
    let missing: Vec<&str> = formats
        .iter()
        .filter(|f| !snapshot.outputs(f))
        .map(Format::as_str)
        .collect();
    if !missing.is_empty() {
        let mut names: Vec<&str> = Vec::new();
        for (_, parser) in snapshot.parser_declarations() {
            for spec in &parser.outputs {
                if parser.makes(kind, &spec.format) && !names.contains(&spec.format.as_str()) {
                    names.push(spec.format.as_str());
                }
            }
        }
        return Err(ApiError::unavailable(
            "format_unavailable",
            format!(
                "no running service can currently produce: {}; formats available now of a file \
                 of the kind {kind}: {}",
                missing.join(", "),
                if names.is_empty() {
                    "none".to_string()
                } else {
                    names.join(", ")
                }
            ),
        ));
    }
    snapshot.assign_file(kind, formats).map_err(|unmade| {
        let said: Vec<String> = unmade
            .iter()
            .map(|format| format!("{format} is not made of a file of the kind {kind}"))
            .collect();
        ApiError::bad_request("invalid_formats", said.join("; "))
    })
}

/// Fail unless some live scraper kind `rungs` names can serve every requested format (itself or
/// through a parser, by the planner's rule: [`Snapshot::serving`]) and runs every action verb the
/// request uses (`verbs`).
pub(crate) fn check(
    snapshot: &Snapshot,
    rungs: Rungs<'_>,
    formats: &[Format],
    verbs: &[Verb],
) -> Result<(), ApiError> {
    let serves = |verbs: &[Verb], formats: &[Format]| {
        let needs = Needs {
            verbs,
            formats,
            ..Needs::default()
        };
        !snapshot.serving(needs, rungs.ladder()).is_empty()
    };
    if !serves(&[], &[]) {
        return Err(ApiError::unavailable(
            "no_scrapers",
            rungs.none_serves(snapshot, "a request"),
        ));
    }
    let missing: Vec<&str> = formats
        .iter()
        .filter(|f| !serves(&[], std::slice::from_ref(*f)))
        .map(Format::as_str)
        .collect();
    if !missing.is_empty() {
        let available: Vec<Format> = snapshot
            .formats()
            .into_iter()
            .map(|spec| spec.format)
            .filter(|f| serves(&[], std::slice::from_ref(f)))
            .collect();
        let names: Vec<&str> = available.iter().map(Format::as_str).collect();
        return Err(ApiError::unavailable(
            "format_unavailable",
            format!(
                "no running service can currently produce: {}; formats available now: {}",
                missing.join(", "),
                if names.is_empty() {
                    "none".to_string()
                } else {
                    names.join(", ")
                }
            ),
        ));
    }
    if serves(verbs, formats) {
        return Ok(());
    }
    if !serves(verbs, &[]) {
        let names: Vec<&str> = verbs.iter().map(|v| v.as_str()).collect();
        return Err(ApiError::unavailable(
            "actions_unavailable",
            format!(
                "no running scraper runs every action verb used: {}",
                names.join(", ")
            ),
        ));
    }
    let what = if verbs.is_empty() {
        "all formats"
    } else {
        "the actions together with the formats"
    };
    Err(ApiError::unavailable(
        "capability_unavailable",
        format!(
            "no single running scraper supports {what}: {}",
            Format::join(formats)
        ),
    ))
}

/// `GET /v1/capabilities`.
pub(crate) fn describe(snapshot: &Snapshot, limits: &Limits) -> CapabilitiesView {
    let scrapers = snapshot
        .scrapers
        .iter()
        .map(|(kind, Declaration { accepts, outputs })| ScraperView {
            scraper: kind.clone(),
            accepts: accepts.clone(),
            outputs: outputs.clone(),
            warm: snapshot
                .warm
                .values()
                .flatten()
                .filter(|page| &page.scraper == kind)
                .count(),
        })
        .collect();
    let parsers = snapshot
        .parsers
        .iter()
        .map(|(name, p)| ParserView {
            parser: name.clone(),
            accepts: p.declaration.accepts.clone(),
            outputs: p.declaration.outputs.clone(),
        })
        .collect();
    CapabilitiesView {
        formats: snapshot.formats(),
        scrapers,
        parsers,
        limits: LimitsView {
            default_formats: limits.default_formats.clone(),
            max_actions: MAX_ACTIONS,
        },
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/services/requests/capabilities/mod.rs"]
mod tests;
