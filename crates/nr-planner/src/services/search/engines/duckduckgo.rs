//! `DuckDuckGo`'s no-script page, `https://html.duckduckgo.com/html/?q=<query>` (current markup).

use url::Url;

use super::{Engine, Form, Next, Place, class, web};

pub(super) const DUCKDUCKGO: Engine = Engine {
    name: "duckduckgo",
    first_size: 10,
    later_size: 15,
    first_url,
    form,
    next,
    place,
    target,
};

/// Where it is asked.
const PAGE: &str = "https://html.duckduckgo.com/html/";

/// The names its Next form's fields are read by.
const S: &str = "next_s";
const DC: &str = "next_dc";
const VQD: &str = "next_vqd";

fn first_url(query: &str) -> String {
    Url::parse_with_params(PAGE, [("q", query)])
        .expect("DuckDuckGo's address parses")
        .to_string()
}

/// Its Next form's fields `s`, `dc` and `vqd`.
fn form() -> Vec<(&'static str, String)> {
    let next = format!(
        "(//div[{}]/form[.//input[@type='submit' and @value='Next']])[1]",
        class("nav-link")
    );
    [(S, "s"), (DC, "dc"), (VQD, "vqd")]
        .into_iter()
        .map(|(name, field)| {
            (
                name,
                format!("string({next}//input[@name='{field}']/@value)"),
            )
        })
        .collect()
}

/// The page its Next form names; none when the page has no Next form, or none with its `vqd`.
fn next(query: &str, _offset: u32, form: &Form) -> Result<Next, String> {
    let (Some(s), Some(vqd)) = (form.get(S), form.get(VQD)) else {
        return Err("the page has no Next form with its vqd: it is the last".to_owned());
    };
    let offset: u32 = s
        .parse()
        .map_err(|_| format!("its Next form's s, {s:?}, is no offset"))?;
    let dc = form
        .get(DC)
        .cloned()
        .unwrap_or_else(|| (offset + 1).to_string());
    let url = Url::parse_with_params(
        PAGE,
        [
            ("q", query),
            ("s", s.as_str()),
            ("nextParams", ""),
            ("v", "l"),
            ("o", "json"),
            ("dc", dc.as_str()),
            ("api", "d.js"),
            ("vqd", vqd.as_str()),
            ("kl", "wt-wt"),
        ],
    )
    .expect("DuckDuckGo's address parses")
    .to_string();
    Ok(Next { offset, url })
}

fn place(i: u32) -> Place {
    let result = format!(
        "(//div[@id='links']/div[{} and not({})])[{i}]",
        class("web-result"),
        class("result--ad")
    );
    let link = format!("{result}//a[{}]", class("result__a"));
    Place {
        url: format!("string({link}/@href)"),
        title: format!("normalize-space({link})"),
        snippet: format!("normalize-space({result}//*[{}])", class("result__snippet")),
    }
}

/// The target of `DuckDuckGo`'s redirect (its `uddg`), else `href` itself.
fn target(href: &str) -> Option<String> {
    let base = Url::parse("https://duckduckgo.com/").expect("DuckDuckGo's address parses");
    let url = base.join(href).ok()?;
    let redirect = url
        .host_str()
        .is_some_and(|host| host == "duckduckgo.com" || host.ends_with(".duckduckgo.com"))
        && url.path() == "/l/";
    if !redirect {
        return web(url.as_str());
    }
    let (_, uddg) = url.query_pairs().find(|(name, _)| name == "uddg")?;
    web(&uddg)
}

#[cfg(test)]
#[path = "../../../../tests/unit/services/search/engines/duckduckgo.rs"]
mod tests;
