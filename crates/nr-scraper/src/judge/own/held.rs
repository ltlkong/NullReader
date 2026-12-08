//! The rules of own requests (`of: own-request`) asked of a live page's own requests its site did
//! not serve as asked.

use http::HeaderMap;
use nr_shared::site::UrlCleaner;

use super::OwnRequest;
use crate::content::charset;
use crate::judge::compile::Compiled;
use crate::judge::inspect::Facts;
use crate::judge::judging::{Document, Eval, Replied, Slot, Tri, Unanswered};

/// Which of the set's rules of own requests hold of `requests`, by the rules' numbers
/// (`Ready::own`), or why one that none holds could not be answered.
pub(crate) fn held(
    rules: &Compiled,
    requests: &[OwnRequest],
    cleaner: &dyn UrlCleaner,
) -> Vec<Result<bool, String>> {
    let set = rules.rules();
    let mut held = vec![Ok(false); set.own().rules];
    if held.is_empty() {
        return held;
    }
    let facts = Facts::default();
    let mut slots = vec![Slot::default(); set.slots()];
    for request in requests {
        let Some((headers, cookies, body)) = request.reply() else {
            continue;
        };
        let reply = Replied::new(
            (
                request.status().unwrap_or_default(),
                HeaderMap::clone(headers),
                cookies.to_vec(),
            ),
            None,
            (request.asked_url(), request.final_url()),
            cleaner,
            &rules.lists,
        );
        // Read by the charset its reply named, as a page is.
        let sniffed = html_encoding::sniff(body, charset(headers).as_deref());
        let body = Document::new(std::slice::from_ref(body), body.len(), sniffed);
        // What a test kept of the request before is not this one's.
        slots.fill(Slot::default());
        let mut eval = Eval {
            reply: &reply,
            facts: &facts,
            slots: &mut slots,
            forced: true,
            body: Some(&body),
            page: None,
        };
        for rule in set.rules() {
            if let Some(n) = rule.own
                && held[n] != Ok(true)
            {
                match eval.all(&rule.when) {
                    Ok(Tri::Holds) => held[n] = Ok(true),
                    Ok(_) => {}
                    Err(Unanswered::Address(why)) => {
                        if held[n].is_ok() {
                            held[n] = Err(why);
                        }
                    }
                    Err(Unanswered::Page(_)) => unreachable!(
                        "a rule of own requests reads only what a request has (`own::check`)"
                    ),
                }
            }
        }
    }
    held
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/own/held.rs"]
mod tests;
