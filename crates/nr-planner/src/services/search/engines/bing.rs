//! Bing's result page, `https://www.bing.com/search?q=<query>&first=<offset + 1>` (current markup).

use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine as _};
use url::Url;

use super::{Engine, Form, Next, Place, class, web};

pub(super) const BING: Engine = Engine {
    name: "bing",
    first_size: 10,
    later_size: 10,
    first_url,
    form: Vec::new,
    next,
    place,
    target,
};

fn first_url(query: &str) -> String {
    page_url(query, 0)
}

/// The page at `offset`, whatever the page read says: its results by its address alone.
#[expect(
    clippy::unnecessary_wraps,
    reason = "every engine's next page is one type, and another engine's may be none"
)]
fn next(query: &str, offset: u32, _form: &Form) -> Result<Next, String> {
    Ok(Next {
        offset,
        url: page_url(query, offset),
    })
}

fn page_url(query: &str, offset: u32) -> String {
    let first = (offset + 1).to_string();
    Url::parse_with_params(
        "https://www.bing.com/search",
        [("q", query), ("first", first.as_str())],
    )
    .expect("Bing's address parses")
    .to_string()
}

fn place(i: u32) -> Place {
    let result = format!("(//ol[@id='b_results']/li[{}])[{i}]", class("b_algo"));
    Place {
        url: format!("string({result}//h2//a/@href)"),
        title: format!("normalize-space({result}//h2//a)"),
        snippet: format!(
            "normalize-space(({result}//div[{}]//p)[1])",
            class("b_caption")
        ),
    }
}

/// The target of Bing's redirect, else `href` itself.
fn target(href: &str) -> Option<String> {
    let url = Url::parse(href).ok()?;
    let redirect = url
        .host_str()
        .is_some_and(|host| host == "bing.com" || host.ends_with(".bing.com"))
        && url.path() == "/ck/a";
    if !redirect {
        return web(href);
    }
    let (_, u) = url.query_pairs().find(|(name, _)| name == "u")?;
    let encoded = u.strip_prefix("a1")?.trim_end_matches('=');
    let decoded = BASE64_URL_SAFE_NO_PAD.decode(encoded).ok()?;
    web(std::str::from_utf8(&decoded).ok()?)
}

#[cfg(test)]
#[path = "../../../../tests/unit/services/search/engines/bing.rs"]
mod tests;
