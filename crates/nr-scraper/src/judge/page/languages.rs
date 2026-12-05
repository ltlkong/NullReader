//! The languages a page's elements offer as choices.

use std::collections::{BTreeMap, HashMap};

use nr_shared::site::site;
use url::{Host, Url};

use super::texts;
use crate::judge::tree::{NodeId, Tree};

/// ISO 639-1's language codes in use, in order, a space between two.
const LANGUAGES: &str = "aa ab ae af ak am an ar as av ay az ba be bg bi bm bn bo br bs ca ce ch \
co cr cs cu cv cy da de dv dz ee el en eo es et eu fa ff fi fj fo fr fy ga gd gl gn gu gv ha he \
hi ho hr ht hu hy hz ia id ie ig ii ik io is it iu ja jv ka kg ki kj kk kl km kn ko kr ks ku kv \
kw ky la lb lg li ln lo lt lu lv mg mh mi mk ml mn mr ms mt my na nb nd ne ng nl nn no nr nv ny \
oc oj om or os pa pi pl ps pt qu rm rn ro ru rw sa sc sd se sg si sk sl sm sn so sq sr ss st su \
sv sw ta te tg th ti tk tn to tr ts tt ty ug uk ur uz ve vi vo wa wo xh yi yo za zh zu";

/// ISO 3166-1's country codes (alpha-2), with the two it reserves that pages write (`eu`, `uk`) and
/// Kosovo's (`xk`), in order, in lower case.
const REGIONS: &str = "ad ae af ag ai al am ao aq ar as at au aw ax az ba bb bd be bf bg bh bi bj \
bl bm bn bo bq br bs bt bv bw by bz ca cc cd cf cg ch ci ck cl cm cn co cr cu cv cw cx cy cz de \
dj dk dm do dz ec ee eg eh er es et eu fi fj fk fm fo fr ga gb gd ge gf gg gh gi gl gm gn gp gq \
gr gs gt gu gw gy hk hm hn hr ht hu id ie il im in io iq ir is it je jm jo jp ke kg kh ki km kn \
kp kr kw ky kz la lb lc li lk lr ls lt lu lv ly ma mc md me mf mg mh mk ml mm mn mo mp mq mr ms \
mt mu mv mw mx my mz na nc ne nf ng ni nl no np nr nu nz om pa pe pf pg ph pk pl pm pn pr ps pt \
pw py qa re ro rs ru rw sa sb sc sd se sg sh si sj sk sl sm sn so sr ss st sv sx sy sz tc td tf \
tg th tj tk tl tm tn to tr tt tv tw tz ua ug uk um us uy uz va vc ve vg vi vn vu wf ws xk ye yt \
za zm zw";

/// The United Nations' areas a locale names a region by, in order.
const AREAS: &str = "001 002 003 005 009 011 013 014 015 017 018 019 021 029 030 034 035 039 053 \
054 057 061 142 143 145 150 151 154 155 202 419";

/// `code` as `table` lists it; none for one it does not list.
fn listed(table: &'static str, width: usize, code: &str) -> Option<&'static str> {
    let step = width + 1;
    let at = |i: usize| &table[i * step..i * step + width];
    let (mut low, mut high) = (0, table.len().div_ceil(step));
    while low < high {
        let middle = low.midpoint(high);
        match at(middle).cmp(code) {
            std::cmp::Ordering::Less => low = middle + 1,
            std::cmp::Ordering::Greater => high = middle,
            std::cmp::Ordering::Equal => return Some(at(middle)),
        }
    }
    None
}

/// The languages by their names in their own languages, each name as its words ([`texts::words`]),
/// one space between two.
#[derive(Debug)]
pub(crate) struct LanguageNames {
    by_name: HashMap<String, &'static str>,
    /// The most words a name has.
    most_words: usize,
}

impl LanguageNames {
    /// `names`: each language's code with its names.
    pub(crate) fn compile(names: &BTreeMap<String, Vec<String>>) -> Result<Self, String> {
        let mut by_name = HashMap::new();
        let mut most_words = 0;
        for (code, its_names) in names {
            let language = listed(LANGUAGES, 2, code)
                .ok_or_else(|| format!("`{code}` is no ISO 639-1 language code"))?;
            for name in its_names {
                let words = texts::words(name);
                if words.is_empty() {
                    return Err(format!("`{code}`: {name:?} has no letter"));
                }
                most_words = most_words.max(words.len());
                if let Some(other) = by_name.insert(words.join(" "), language)
                    && other != language
                {
                    return Err(format!("{name:?} names both `{other}` and `{code}`"));
                }
            }
        }
        Ok(Self {
            by_name,
            most_words,
        })
    }

    /// The language the words name: all of them, or the most of the first that make a name.
    fn named_by(&self, words: &[String]) -> Option<&'static str> {
        (1..=words.len().min(self.most_words))
            .rev()
            .find_map(|count| self.by_name.get(&words[..count].join(" ")).copied())
    }
}

/// A language something says, and whether it says it for sure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Said {
    language: &'static str,
    sure: bool,
}

/// What a written tag says: two letters alone the language they are the code of, not for sure.
fn said_by_tag(written: &str) -> Option<Said> {
    let tag = written.trim().replace('_', "-").to_ascii_lowercase();
    let mut parts = tag.split('-');
    let language = listed(LANGUAGES, 2, parts.next()?)?;
    let is_script = |part: &str| part.len() == 4 && part.bytes().all(|b| b.is_ascii_lowercase());
    let region = match (parts.next(), parts.next(), parts.next()) {
        (None, ..) => {
            return Some(Said {
                language,
                sure: false,
            });
        }
        (Some(script), None, _) if is_script(script) => None,
        (Some(region), None, _) => Some(region),
        (Some(script), Some(region), None) if is_script(script) => Some(region),
        _ => return None,
    };
    let known = |region: &str| match region.len() {
        2 => listed(REGIONS, 2, region).is_some(),
        3 => listed(AREAS, 3, region).is_some(),
        _ => false,
    };
    region.is_none_or(known).then_some(Said {
        language,
        sure: true,
    })
}

/// What a tag written as a language says (an `hreflang`, a `lang`).
fn said_by_language_tag(written: &str) -> Option<Said> {
    said_by_tag(written).map(|said| Said { sure: true, ..said })
}

/// What a link's `address` says, read against the page's address.
fn said_by_address(address: &str, page: &Url, said: &mut Vec<Said>) {
    let Ok(url) = page.join(address) else {
        return;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return;
    }
    said.extend(
        url.path_segments()
            .into_iter()
            .flatten()
            .filter_map(said_by_tag),
    );
    said.extend(
        url.query_pairs()
            .filter_map(|(_, value)| said_by_tag(&value)),
    );
    if url.host() == page.host() {
        return;
    }
    if let Some(Host::Domain(host)) = url.host()
        && let Some(below) = host.strip_suffix(site(host))
        && let Some(label) = below.split('.').next()
        && label.len() == 2
    {
        said.extend(said_by_tag(label));
    }
}

/// What an element's text says.
fn said_by_text(text: &str, names: &LanguageNames) -> Option<Said> {
    if let Some(said) = said_by_tag(text) {
        return Some(said);
    }
    let words = texts::words(text);
    let tag = (words.len() <= 3)
        .then(|| said_by_tag(&words.join("-")))
        .flatten();
    tag.or_else(|| {
        names.named_by(&words).map(|language| Said {
            language,
            sure: true,
        })
    })
}

/// The language an element offers; none for one that offers none.
fn offered(
    tree: &dyn Tree,
    element: NodeId,
    page: Option<&Url>,
    names: &LanguageNames,
) -> Option<&'static str> {
    let mut said = Vec::new();
    for attribute in ["hreflang", "lang"] {
        said.extend(tree.attr(element, attribute).and_then(said_by_language_tag));
    }
    match tree.name(element) {
        "a" => {
            if let (Some(address), Some(page)) = (tree.attr(element, "href"), page) {
                said_by_address(address, page, &mut said);
            }
        }
        "option" => said.extend(tree.attr(element, "value").and_then(said_by_tag)),
        _ => {}
    }
    said.extend(said_by_text(&texts::content(tree, element), names));
    said.iter()
        .find(|s| s.sure)
        .or(said.first())
        .map(|s| s.language)
}

/// The languages the elements among `nodes` offer, each once, in their order, joined by spaces.
pub(crate) fn offered_languages(
    tree: &dyn Tree,
    nodes: &[NodeId],
    page_url: &str,
    names: &LanguageNames,
) -> String {
    let page = Url::parse(page_url).ok();
    let mut languages: Vec<&str> = Vec::new();
    for &node in nodes {
        if !tree.is_element(node) {
            continue;
        }
        if let Some(language) = offered(tree, node, page.as_ref(), names)
            && !languages.contains(&language)
        {
            languages.push(language);
        }
    }
    languages.join(" ")
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/page/languages.rs"]
mod tests;
