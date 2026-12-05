use super::*;

fn hashed(url: &str) -> bool {
    is_content_hashed(&Url::parse(url).unwrap())
}

#[test]
fn a_build_tools_hash_names_the_content() {
    for url in [
        // A whole word of 8 to 15 hex digits.
        "https://shop.example/static/js/main.3f2a9c1b.js",
        "https://shop.example/app.css?v=3f2a9c1b",
        // A run of 16 or more hex digits anywhere.
        "https://shop.example/assets/app-0123456789abcdef0123.js",
        "https://shop.example/assets/d41d8cd98f00b204e9800998ecf8427e/app.js",
        // Rollup's and esbuild's base64url after the name.
        "https://shop.example/assets/index-BxY7_aQ2.js",
        "https://shop.example/assets/chunk.Ab3dEf9h.min.js.map",
        // A name that is a digest whole.
        "https://shop.example/_nuxt/ClywAx10.js",
        // A deploy's version folder.
        "https://shop.example/static/version1794990925/frontend/app.js",
        "https://shop.example/static/v1794990925/app.css",
    ] {
        assert!(hashed(url), "{url}");
    }
}

#[test]
fn a_release_a_name_or_a_short_id_names_none() {
    for url in [
        "https://cdn.example/ajax/libs/jquery/3.7.1/jquery.min.js",
        "https://shop.example/fonts/OpenSans-SemiBold.woff2",
        "https://shop.example/js/polyfills.js",
        "https://shop.example/js/main2024.js",
        "https://shop.example/js/runtime-main.js",
        "https://shop.example/v2/app.js",
        "https://shop.example/static/version12345/app.js",
        // A timestamp: digits with no hex letter.
        "https://shop.example/app.js?t=1794990925123456",
        // A hash with no digit (one in four of Rollup's).
        "https://shop.example/assets/index-BxYqzaQw.js",
        // A host label is a tenant, not a file.
        "https://3f2a9c1b3f2a9c1b3f2a.cdn.example/app.js",
    ] {
        assert!(!hashed(url), "{url}");
    }
}

#[test]
fn the_interception_answers_it() {
    let interception = crate::judge::judges::base().interception();
    let url = Url::parse("https://shop.example/static/js/main.3f2a9c1b.js").unwrap();
    assert!(interception.is_content_hashed(&url));
    let url = Url::parse("https://shop.example/js/app.js").unwrap();
    assert!(!interception.is_content_hashed(&url));
}
