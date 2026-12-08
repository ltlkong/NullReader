//! Live light-readiness check against Lightpanda and the bench origin, using
//! a config file (`NR_LIGHT_READY_CONFIG`) that can reach the renderer and
//! the bench origin:
//!
//! `NR_LIGHT_READY_CONFIG=...
//! cargo test -p nr-scraper-wreqlightpanda --lib -- --ignored wreqlightpanda_ready --nocapture`
//!
//! A page that becomes whole must be delivered no sooner than it is whole.

use nr_shared::config::ConfigFile;
use nr_testing::light::{Fixture, engine, ready};

use crate::lightpanda::{Config, Lightpanda};
use crate::wreq::WreqClient;

/// The pages, and what is Lightpanda's of each. The late data is ready well before the time a
/// request is given (2 s at least) past its reply.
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
    // Its element's focus redefined as React Aria does and assigned again as Zag does (StockX's
    // pages).
    (
        "/nr-shell/focus.html",
        Some(0),
        None,
        Some("The focus was redefined and assigned again"),
    ),
    // Its next view drawn once its reply came and its linked style sheets are in
    // `document.styleSheets`, else after 2 s of waiting for each (GitHub's tabs after a click):
    // Lightpanda loads them (`--load-resources stylesheet`).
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
    ("/ready/late-xhr.html", Some(1500), Some(3000), None),
    ("/ready/loader.html", Some(3000), None, None),
    ("/ready/blank.html", Some(1200), None, None),
    ("/ready/pings.html", Some(0), None, None),
    ("/ready/stuck.html", None, None, None),
    // Each ends the page's activity as a browser's would.
    (
        "/ready/cross-site.html",
        Some(1500),
        Some(3000),
        Some("The first listing"),
    ),
    (
        "/ready/tiny.html",
        Some(1000),
        Some(2500),
        Some("The tiny reply came."),
    ),
    (
        "/ready/post.html",
        Some(1000),
        Some(2500),
        Some("The first listing"),
    ),
    (
        "/ready/beacon.html",
        Some(0),
        Some(1500),
        Some("The beacon went out."),
    ),
    ("/ready/never.html", Some(0), Some(3000), None),
    // Its content slotted into a wrapper in a shadow tree, which the document's rule hides in
    // Lightpanda alone: read as a browser draws it, at once (the probe's correction, `drawn`).
    (
        "/ready/slotted.html",
        Some(0),
        Some(1500),
        Some("Slotted into the app"),
    ),
    // The same, its content hidden by its own styles: blank until the page is quiet.
    ("/ready/slotted-hidden.html", Some(1500), None, None),
];

#[tokio::test]
#[ignore = "needs Lightpanda and the bench origin"]
async fn wreqlightpanda_ready() {
    // What the engine logs, as `RUST_LOG` names it.
    nr_shared::lifecycle::init(
        "wreqlightpanda-ready",
        nr_shared::lifecycle::LogFormat::Text,
    );
    let config = std::env::var("NR_LIGHT_READY_CONFIG").expect("NR_LIGHT_READY_CONFIG");
    let lightpanda = ConfigFile::read(&config)
        .unwrap()
        .optional_section::<Config>()
        .unwrap()
        .expect("a lightpanda section");
    let engine = engine(
        &config,
        WreqClient::new().unwrap(),
        Lightpanda::new(lightpanda),
    );
    ready(&engine, FIXTURES).await;
}
