//! The rules of own requests (`of: own-request`) asked of a live page's own requests its site did
//! not serve as asked.

use http::HeaderMap;
use nr_shared::site::UrlCleaner;

use super::document::Document;
use super::eval::{Eval, Replied, Slot, Tri, Unanswered};
use crate::content::charset;
use crate::judge::compile::Compiled;
use crate::judge::facts::OwnRequest;
use crate::judge::inspect::Facts;
use crate::judge::reply::{check_address, sent_home, way_back};

/// Which of the set's rules of own requests hold of `requests`, by the rules' numbers
/// (`Ready::own`), or why one that none holds could not be answered.
pub(super) fn held(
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
        let (asked, served) = (request.asked_url(), request.final_url());
        let reply = Replied {
            status: request.status().unwrap_or_default(),
            headers: HeaderMap::clone(headers),
            cookies: cookies.to_vec(),
            document: None,
            asked_url: asked.to_string(),
            final_url: served.to_string(),
            sent_home: sent_home(asked, served, cleaner),
            check_address: check_address(asked, served, &rules.lists),
            way_back: way_back(asked, served),
            measurements: None,
            loading: None,
            own: Vec::new(),
        };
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
                        "a rule of own requests reads only what a request has (`compile::own::check`)"
                    ),
                }
            }
        }
    }
    held
}

#[cfg(test)]
#[path = "../../../../tests/unit/judge/judging/judgement/own.rs"]
mod tests;
