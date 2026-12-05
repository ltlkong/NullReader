use serde_json::json;
use url::Url;

use super::*;
use crate::page::pages::parsed;

#[test]
fn the_media_the_html_names_by_the_standards_own_attributes() {
    let html = r#"<html><body>
          <a href="/p/1"><img src="/i/1.jpg" alt="" width="640" height="50%"
            srcset="/i/1-2x.jpg 2x, data:image/gif;base64,R0 1x"></a>
          <picture>
            <source media="(min-width: 800px)" srcset="/i/w.webp 800w" type="image/webp">
            <img srcset="/i/s.jpg 400w" alt="Shoe" title="A shoe">
          </picture>
          <img data-src="/lazy.jpg" src="data:image/gif;base64,R0">
          <img src="">
          <video src="/v.mp4" poster="/v.jpg" width="1280.5" title=" Clip ">
            <source src="/v.webm" type="video/webm">
          </video>
          <video src="blob:https://site.example/1"></video>
          <audio><source src="/a.mp3" type="audio/mpeg"><source src="data:audio/wav,x"></audio>
          <template><img src="/kept.jpg"></template>
        </body></html>"#;
    let page = parsed(html, &Url::parse("https://site.example/shop").unwrap());
    assert_eq!(
        serde_json::to_value(of_page(&page)).unwrap(),
        json!({
            "images": [
                {
                    "url": "https://site.example/i/1.jpg",
                    "alt": "",
                    "title": null,
                    "width": 640,
                    "height": null,
                    "candidates": [{
                        "url": "https://site.example/i/1-2x.jpg",
                        "width": null, "density": 2.0, "media": null, "type": null,
                    }],
                    "link": "https://site.example/p/1",
                },
                {
                    "url": null,
                    "alt": "Shoe",
                    "title": "A shoe",
                    "width": null,
                    "height": null,
                    "candidates": [
                        {
                            "url": "https://site.example/i/w.webp",
                            "width": 800, "density": null,
                            "media": "(min-width: 800px)", "type": "image/webp",
                        },
                        {
                            "url": "https://site.example/i/s.jpg",
                            "width": 400, "density": null, "media": null, "type": null,
                        },
                    ],
                    "link": null,
                },
            ],
            "videos": [{
                "url": "https://site.example/v.mp4",
                "poster": "https://site.example/v.jpg",
                "title": "Clip",
                "width": 1280,
                "height": null,
                "sources": [{"url": "https://site.example/v.webm", "type": "video/webm"}],
            }],
            "audios": [{
                "url": null,
                "title": null,
                "sources": [{"url": "https://site.example/a.mp3", "type": "audio/mpeg"}],
            }],
        })
    );
}
