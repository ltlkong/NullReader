use bytes::Bytes;
use serde_json::json;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::*;

fn document(url: &str, body: Vec<u8>) -> Document {
    Document {
        url: Url::parse(url).unwrap(),
        charset: None,
        formats: vec![BRANDING.format],
        body: Bytes::from(body),
        snapshots: Vec::new(),
        pages: crate::page::pages::pages(),
        asked: crate::interfaces::asks::asked(),
        element_traces: crate::interfaces::asks::element_traces(),
        stop: crate::Stop::new(CancellationToken::new()),
    }
}

async fn branding_of(doc: Document) -> serde_json::Value {
    let (sink, mut collected) = crate::interfaces::sink::sink();
    // Sinks are bounded: drain while the conversion runs.
    let mut out = crate::Outputs::default();
    out.insert(BRANDING.format, sink);
    let page = DocumentPage::new(&doc, true);
    let (done, bytes) = tokio::join!(BrandingParser.convert(doc, page, out), collected.collect());
    done.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// The look of an element as the output writes it.
fn look(
    color: &str,
    background: Option<&str>,
    families: &[&str],
    size: f64,
    weight: f64,
) -> serde_json::Value {
    json!({
        "color": color,
        "background": background,
        "font_families": families,
        "font_size_px": size,
        "font_weight": weight,
    })
}

#[tokio::test]
async fn a_page_s_branding_from_its_tags_its_json_ld_and_its_own_style() {
    let html = std::fs::read(format!(
        "{}/tests/fixtures/parsers/branding/page.html",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let out = branding_of(document("https://acme.example/pricing", html)).await;
    let body_font = ["Inter", "system-ui", "sans-serif"];
    let none = serde_json::Value::Null;
    assert_eq!(
        out,
        json!({
            "names": [
                {"value": "Acme", "sources": ["og:site_name", "json-ld WebSite"]},
                {"value": "Acme Inc.", "sources": ["json-ld Organization"]},
                {"value": "Pricing – Acme", "sources": ["title"]},
            ],
            "taglines": [
                {"value": "Tools that last", "sources": ["json-ld slogan"]},
                {"value": "Plans for every team.", "sources": ["description", "og:description"]},
            ],
            "logos": [
                {
                    "source": "header", "evidence": "alt is site name",
                    "url": "https://acme.example/images/acme.svg", "markup": none,
                    "alt": "Acme", "width": 120, "height": 32,
                    "sizes": none, "type": none, "color": none,
                },
                {
                    "source": "json-ld", "evidence": "Organization",
                    "url": "https://acme.example/images/logo-512.png", "markup": none,
                    "alt": none, "width": 512, "height": 512,
                    "sizes": none, "type": none, "color": none,
                },
                {
                    "source": "link-icon", "evidence": "icon",
                    "url": "https://acme.example/favicon.ico", "markup": none,
                    "alt": none, "width": none, "height": none,
                    "sizes": "32x32", "type": none, "color": none,
                },
                {
                    "source": "link-icon", "evidence": "mask-icon",
                    "url": "https://acme.example/mask.svg", "markup": none,
                    "alt": none, "width": none, "height": none,
                    "sizes": none, "type": none, "color": "#0a5cff",
                },
                {
                    "source": "og:image", "evidence": "og:image",
                    "url": "https://acme.example/images/share.png", "markup": none,
                    "alt": none, "width": 1200, "height": 630,
                    "sizes": none, "type": none, "color": none,
                },
            ],
            "declared_colors": [
                {"color": "#0b5fff", "source": "theme-color"},
                {"color": "#0b5fff", "source": "msapplication-TileColor"},
                {"color": "#0a5cff", "source": "mask-icon"},
            ],
            "style": {
                // The body's background is the root's.
                "page": look("#1a1a2e", Some("#fafafa"), &body_font, 16.0, 400.0),
                "link": look("#0b5fff", None, &body_font, 16.0, 400.0),
                // The browser's own font for a control, at its size.
                "button": look("#ffffff", Some("#0b5fff"), &[], 13.333_333, 600.0),
                "headings": {
                    "h1": look("#1a1a2e", None, &["Georgia", "serif"], 40.0, 700.0),
                    "h2": look("#444444", None, &body_font, 24.0, 700.0),
                    "h3": none, "h4": none, "h5": none, "h6": none,
                },
                // 98 characters shown; the hidden link's are none of them.
                "palette": [
                    {"color": "#1a1a2e", "share": 0.735},
                    {"color": "#ffffff", "share": 0.102},
                    {"color": "#444444", "share": 0.092},
                    {"color": "#0b5fff", "share": 0.071},
                ],
                "fonts": [
                    {"families": body_font, "share": 0.827},
                    {"families": [], "share": 0.102},
                    {"families": ["Georgia", "serif"], "share": 0.071},
                ],
            },
        })
    );
}

#[tokio::test]
async fn the_first_shown_link_and_button_pass_over_hidden_ones() {
    let html =
        b"<style>.gone { display: none } a { color: #123456 } .here { color: #abcdef }</style>\
        <a class=\"gone\" href=\"/a\">Gone</a><a hidden href=\"/b\">Hidden</a>\
        <a class=\"here\" href=\"/c\">Here</a>\
        <button style=\"visibility: hidden\">Hidden</button>\
        <div role=\"button\" style=\"color: rgb(0 128 0)\">Go</div>";
    let out = branding_of(document("https://site.example/", html.to_vec())).await;
    assert_eq!(out["style"]["link"]["color"], "#abcdef");
    assert_eq!(out["style"]["button"]["color"], "#008000");
}
