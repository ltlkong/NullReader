//! Live light-readiness check against moli and the bench origin, using a
//! config file (`NR_LIGHT_READY_CONFIG`) that can reach the renderer and
//! the bench origin:
//!
//! `NR_LIGHT_READY_CONFIG=...
//! cargo test -p nr-scraper-wreqmoli --lib -- --ignored wreqmoli_ready --nocapture`
//!
//! A page that becomes whole must be delivered no sooner than it is whole.

use nr_scraper::{LightEngine, ScrapeEngine};
use nr_shared::config::ConfigFile;
use nr_testing::engine::Equipped;
use nr_testing::light::{BENCH_ORIGIN, Fixture, context, engine, held_html, ready};

use crate::moli::{Config, Moli};
use crate::wreq::WreqClient;

/// The pages, and how long after its commit each is whole in moli, and what it holds then.
const FIXTURES: &[Fixture] = &[
    ("/nr-shell/index.html", Some(0), None, None),
    ("/nr-shell/kinds/index.html", Some(0), None, None),
    ("/nr-shell/scripts.html", Some(0), None, None),
    (
        "/nr-shell/idle.html",
        Some(0),
        None,
        Some("Step 5 of 5 came at an idle moment; no cancelled callback ran"),
    ),
    // Its next view drawn once its reply came and its linked style sheets are in
    // `document.styleSheets`, else after 2 s of waiting for each (GitHub's tabs after a click).
    (
        "/nr-shell/sheets.html",
        Some(300),
        Some(1800),
        Some("Every style sheet the page links was there when it drew"),
    ),
    // Its frames read into it: another site's, with the frame it holds.
    (
        "/nr-shell/framed.html",
        Some(0),
        None,
        Some("A frame in the frame"),
    ),
    ("/ready/late-script.html", Some(2000), None, None),
    ("/ready/late-xhr.html", Some(1500), None, None),
    ("/ready/loader.html", Some(3000), None, None),
    ("/ready/blank.html", Some(1200), None, None),
    ("/ready/pings.html", Some(0), None, None),
    ("/ready/stuck.html", None, None, None),
    // Its content slotted into a wrapper in a shadow tree, shown at once; hidden by its own
    // styles, blank until the page is quiet.
    (
        "/ready/slotted.html",
        Some(0),
        Some(1500),
        Some("Slotted into the app"),
    ),
    ("/ready/slotted-hidden.html", Some(1500), None, None),
];

/// The light engine on moli, as the file at `config` names it.
fn moli_engine(config: &str) -> Equipped<LightEngine> {
    let moli = ConfigFile::read(config)
        .unwrap()
        .optional_section::<Config>()
        .unwrap()
        .expect("a moli section");
    engine(config, WreqClient::new().unwrap(), Moli::new(moli))
}

#[tokio::test]
#[ignore = "needs moli and the bench origin"]
async fn wreqmoli_ready() {
    let config = std::env::var("NR_LIGHT_READY_CONFIG").expect("NR_LIGHT_READY_CONFIG");
    ready(&moli_engine(&config), FIXTURES).await;
}

/// What the page's own scripts read of who the browser is.
#[tokio::test]
#[ignore = "needs moli and the bench origin"]
async fn wreqmoli_identity() {
    let config = std::env::var("NR_LIGHT_READY_CONFIG").expect("NR_LIGHT_READY_CONFIG");
    let engine = moli_engine(&config);
    let ctx = context(&format!("{BENCH_ORIGIN}/nr-shell/identity.html"));
    let fetched = engine.fetch(&ctx).await;
    engine.shutdown().await;
    let page =
        fetched.unwrap_or_else(|err| panic!("not delivered: {}", nr_shared::error::chain(&err)));
    let html = held_html(&page);
    let seen = html
        .split_once("<pre id=\"seen\">")
        .and_then(|(_, rest)| rest.split_once("</pre>"))
        .map(|(seen, _)| {
            seen.replace("&quot;", "\"")
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&amp;", "&")
        })
        .expect("the page's reading");
    println!("SEEN {seen}");
    let seen: serde_json::Value = serde_json::from_str(&seen).expect("the page's reading as JSON");
    let identity = nr_testing::light::IDENTITY.clone();
    let header = |name: &str| {
        identity
            .headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
            .unwrap()
    };
    assert_eq!(seen["userAgent"], header("user-agent"));
    let languages: Vec<&str> = header("accept-language")
        .split(',')
        .map(|tag| tag.split(';').next().unwrap().trim())
        .collect();
    assert_eq!(seen["language"], languages[0]);
    assert_eq!(seen["languages"], serde_json::json!(languages));
    assert_eq!(seen["platform"], identity.navigator_platform);
    // A page over plain HTTP is no secure context, to which a browser gives no
    // `navigator.userAgentData`.
    let data = &seen["userAgentData"];
    if data.is_null() {
        println!("the page's scripts read no navigator.userAgentData");
        return;
    }
    let brands: Vec<serde_json::Value> = header("sec-ch-ua")
        .split(", ")
        .map(|item| {
            let (brand, version) = item.split_once(";v=").unwrap();
            serde_json::json!({"brand": brand.trim_matches('"'), "version": version.trim_matches('"')})
        })
        .collect();
    assert_eq!(data["brands"], serde_json::json!(brands));
    assert_eq!(data["platform"], identity.platform);
    assert_eq!(data["mobile"], false);
    let hints = &identity.client_hints;
    let high = &data["high"];
    assert_eq!(high["architecture"], hints.architecture);
    assert_eq!(high["bitness"], hints.bitness);
    assert_eq!(high["model"], hints.model);
    assert_eq!(high["platformVersion"], hints.platform_version);
    assert_eq!(
        high["fullVersionList"],
        serde_json::json!(hints.full_version_list)
    );
}
