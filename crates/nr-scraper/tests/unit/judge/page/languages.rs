use super::*;
use crate::judge::tree::packages;

fn names() -> LanguageNames {
    let names = [
        ("nl", vec!["Nederlands"]),
        ("fr", vec!["Français"]),
        ("nb", vec!["norsk bokmål"]),
        ("no", vec!["norsk"]),
        ("zh", vec!["中文"]),
    ];
    LanguageNames::compile(
        &names
            .into_iter()
            .map(|(code, names)| {
                (
                    code.to_string(),
                    names.into_iter().map(String::from).collect(),
                )
            })
            .collect(),
    )
    .unwrap()
}

/// What `offered-languages()` gives of the elements `selector` finds in `html`, the page at
/// <https://shop.example/>.
fn offers(html: &str, selector: &str) -> String {
    let packages = packages();
    let tree = packages.tree.parse(html);
    let nodes = packages
        .css
        .compile(selector)
        .unwrap()
        .select(tree.as_ref());
    offered_languages(tree.as_ref(), &nodes, "https://shop.example/", &names())
}

#[test]
fn the_tables_are_in_order_and_every_code_is_found() {
    for (table, width) in [(LANGUAGES, 2), (REGIONS, 2), (AREAS, 3)] {
        let codes: Vec<&str> = table.split(' ').collect();
        assert!(codes.iter().all(|c| c.len() == width), "{table}");
        assert!(codes.windows(2).all(|pair| pair[0] < pair[1]), "{table}");
        for code in codes {
            assert_eq!(listed(table, width, code), Some(code));
        }
    }
    assert_eq!(LANGUAGES.split(' ').count(), 181);
    assert_eq!(REGIONS.split(' ').count(), 252);
    assert_eq!(listed(LANGUAGES, 2, "iw"), None, "withdrawn");
    assert_eq!(listed(LANGUAGES, 2, "us"), None);
    assert_eq!(listed(LANGUAGES, 2, "e"), None);
    assert_eq!(listed(AREAS, 3, "724"), None, "a country's number");
}

#[test]
fn a_tag_says_its_language_and_a_locale_says_it_for_sure() {
    let said = |language, sure| Some(Said { language, sure });
    assert_eq!(said_by_tag("nl"), said("nl", false));
    assert_eq!(said_by_tag(" DE "), said("de", false));
    assert_eq!(said_by_tag("fr-BE"), said("fr", true));
    assert_eq!(said_by_tag("en_us"), said("en", true));
    assert_eq!(said_by_tag("en-uk"), said("en", true));
    assert_eq!(said_by_tag("zh-Hant"), said("zh", true));
    assert_eq!(said_by_tag("zh-Hant-TW"), said("zh", true));
    assert_eq!(said_by_tag("es-419"), said("es", true));
    for none in [
        "us",
        "us-en",
        "go-to",
        "en-zz",
        "en-724",
        "eng",
        "eng-us",
        "en-GB-oxendict",
        "x-default",
        "about",
        "",
        "e",
        "en-",
        "-en",
        "日本",
    ] {
        assert_eq!(said_by_tag(none), None, "{none:?}");
    }
    assert_eq!(said_by_language_tag("de"), said("de", true));
    assert_eq!(said_by_language_tag("x-default"), None);
}

#[test]
fn names_are_read_whole_or_by_their_first_words_in_any_case() {
    let names = names();
    let named = |text: &str| said_by_text(text, &names).map(|s| (s.language, s.sure));
    assert_eq!(named("Nederlands"), Some(("nl", true)));
    assert_eq!(named("  FRANÇAIS (Belgique) "), Some(("fr", true)));
    assert_eq!(
        named("Norsk bokmål"),
        Some(("nb", true)),
        "the most words that make a name"
    );
    assert_eq!(named("Norsk"), Some(("no", true)));
    assert_eq!(named("中文"), Some(("zh", true)));
    assert_eq!(
        named("EN \u{1F1EC}\u{1F1E7}"),
        Some(("en", false)),
        "a tag beside a flag"
    );
    assert_eq!(named("en US"), Some(("en", true)));
    assert_eq!(named("Welkom"), None);
    assert_eq!(
        named("Read more in Nederlands"),
        None,
        "a name begins the text"
    );
}

#[test]
fn a_names_list_is_checked() {
    let compile = |code: &str, names: &[&str]| {
        LanguageNames::compile(&BTreeMap::from([(
            code.to_string(),
            names.iter().map(std::string::ToString::to_string).collect(),
        )]))
    };
    assert_eq!(
        compile("xx", &["Xish"]).unwrap_err(),
        "`xx` is no ISO 639-1 language code"
    );
    assert_eq!(
        compile("nl", &["..."]).unwrap_err(),
        "`nl`: \"...\" has no letter"
    );
    let twice = LanguageNames::compile(&BTreeMap::from([
        ("nb".to_string(), vec!["Norsk".to_string()]),
        ("no".to_string(), vec!["norsk".to_string()]),
    ]));
    assert_eq!(twice.unwrap_err(), "\"norsk\" names both `nb` and `no`");
}

#[test]
fn links_offer_the_languages_their_addresses_name() {
    let page = r#"<body><a href="/nl/">Welkom</a><a href="/fr/">Bienvenue</a>
        <a href="/en/">Welcome</a><a href="/fr/aide">Aide</a><a href="/about">About</a>
        <a href="?lang=de">Willkommen</a><a href="/pt-br/inicio">Bem-vindo</a>
        <a href="mailto:nl@shop.example">Mail</a></body>"#;
    assert_eq!(
        offers(page, "a"),
        "nl fr en de pt",
        "each once, in the page's order"
    );
    assert_eq!(offers(page, "body"), "", "an element that is no choice");
}

#[test]
fn another_hosts_first_label_names_a_language_and_the_pages_own_does_not() {
    let page = r#"<body><a href="https://es.shop.example/">Tienda</a>
        <a href="https://it.other.example/x">Negozio</a>
        <a href="https://shop.example/">Home</a>
        <a href="https://www.shop.example/">Home</a></body>"#;
    assert_eq!(offers(page, "a"), "es it");
    let packages = packages();
    let tree = packages
        .tree
        .parse(r#"<a href="https://de.shop.example/x">Start</a>"#);
    let links = packages.css.compile("a").unwrap().select(tree.as_ref());
    let on = |page: &str| offered_languages(tree.as_ref(), &links, page, &names());
    assert_eq!(
        on("https://de.shop.example/"),
        "",
        "the page's own host says nothing"
    );
    assert_eq!(on("https://shop.example/"), "de");
    assert_eq!(
        on("no address"),
        "",
        "links are read against the page's address"
    );
}

#[test]
fn what_is_said_for_sure_comes_before_what_two_letters_may_be() {
    // The address's `de` may be a language or a country.
    assert_eq!(offers(r#"<a href="/de/" hreflang="fr">x</a>"#, "a"), "fr");
    assert_eq!(offers(r#"<a href="/de/" lang="nl-BE">x</a>"#, "a"), "nl");
    assert_eq!(offers(r#"<a href="/de/fr-ch/">x</a>"#, "a"), "fr");
    assert_eq!(offers(r#"<a href="/de/">Nederlands</a>"#, "a"), "nl");
    assert_eq!(offers(r#"<a href="/de/">x</a>"#, "a"), "de");
    assert_eq!(
        offers(r#"<a href="/us/" hreflang="x-default">x</a>"#, "a"),
        ""
    );
}

#[test]
fn options_and_buttons_offer_by_value_and_text() {
    let page = r#"<select><option value="nl">Kies</option><option value="fr_BE">Choisir</option>
        <option value="12">中文</option><option value="">Language</option></select>
        <button>EN</button><button lang="de">Weiter</button><button>Accept</button>
        <a>Nederlands</a>"#;
    assert_eq!(offers(page, "option"), "nl fr zh");
    assert_eq!(offers(page, "button"), "en de");
    assert_eq!(
        offers(page, "a"),
        "nl",
        "a link with no address, by its text"
    );
}
