//! The `branding` output's shape (JSON).

use serde::Serialize;

/// The `branding` output.
#[derive(Debug, Serialize)]
pub(crate) struct BrandingPart {
    /// What the site calls itself, each value once (white space collapsed) with every place it is
    /// declared, in this order.
    pub names: Vec<Sourced>,
    /// What the site says of itself, each value once with every place it is declared.
    pub taglines: Vec<Sourced>,
    /// Candidates for the site's logo, each with where it was found and why.
    pub logos: Vec<Logo>,
    /// The colours the page declares in its tags, in this order.
    pub declared_colors: Vec<DeclaredColor>,
    pub style: Style,
}

/// A value declared in one place or several, once, with each place.
#[derive(Debug, Serialize)]
pub(crate) struct Sourced {
    pub value: String,
    pub sources: Vec<&'static str>,
}

/// A candidate for the site's logo.
#[derive(Debug, Serialize)]
pub(crate) struct Logo {
    /// Where it was found: an image or inline svg in the page's banner (`header`) or in its first
    /// link to the site's root (`home-link`).
    pub source: &'static str,
    /// Why it is one.
    pub evidence: String,
    /// Its address, absolute (a `data:` image of at most 32 KiB as written); none for an inline
    /// svg.
    pub url: Option<String>,
    /// An inline svg's markup, as the page writes it, when at most 32 KiB.
    pub markup: Option<String>,
    /// Its alt (an svg's `aria-label`; `og:image:alt`).
    pub alt: Option<String>,
    /// Declared, px: its `width` attribute, JSON-LD's width, `og:image:width`.
    pub width: Option<u64>,
    pub height: Option<u64>,
    /// A link icon's `sizes`, as written (`32x32`, `any`).
    pub sizes: Option<String>,
    /// Its media type as declared (an inline svg is `image/svg+xml`).
    #[serde(rename = "type")]
    pub kind: Option<String>,
    /// A mask icon's `color`, hex.
    pub color: Option<String>,
}

/// A colour the page declares in its tags.
#[derive(Debug, Serialize)]
pub(crate) struct DeclaredColor {
    /// Hex, as the style's colours.
    pub color: String,
    pub source: &'static str,
}

/// What the page looks like, from its own style: every colour hex, every font-family list its
/// names.
#[derive(Debug, Serialize)]
pub(crate) struct Style {
    /// The body's: the page's text colour and font.
    pub page: Look,
    /// Its first shown link; none when it shows none.
    pub link: Option<Look>,
    /// Its first shown button (`button`, `[role=button]`, a submit or button input) in page order.
    pub button: Option<Look>,
    /// Its first shown heading of each level (`hN`, or `role=heading` with that level).
    pub headings: Headings,
    /// The colours its shown text is drawn in or on (the text's colour, and the background it
    /// stands on), each once, the most characters first, each with its share of the characters.
    pub palette: Vec<PaletteColor>,
    /// The font-family lists its shown text is drawn in, the most characters first, each with its
    /// share.
    pub fonts: Vec<FontShare>,
}

/// The first shown heading of each level.
#[derive(Debug, Serialize)]
pub(crate) struct Headings {
    pub h1: Option<Look>,
    pub h2: Option<Look>,
    pub h3: Option<Look>,
    pub h4: Option<Look>,
    pub h5: Option<Look>,
    pub h6: Option<Look>,
}

/// How an element looks.
#[derive(Debug, Serialize)]
pub(crate) struct Look {
    /// Its text's colour; none where it cannot be told.
    pub color: Option<String>,
    /// Its background's colour; none where it draws none or it cannot be told.
    pub background: Option<String>,
    /// Its font-family list, a name each, unquoted.
    pub font_families: Vec<String>,
    pub font_size_px: Option<f32>,
    /// 1 to 1000: 400 normal, 700 bold.
    pub font_weight: Option<f32>,
}

/// A colour of the palette.
#[derive(Debug, Serialize)]
pub(crate) struct PaletteColor {
    pub color: String,
    /// Its share of the characters of the page's shown text drawn in it or on it, to a thousandth.
    pub share: f64,
}

/// A font-family list the page's text is drawn in.
#[derive(Debug, Serialize)]
pub(crate) struct FontShare {
    pub families: Vec<String>,
    /// Its share of the characters of the page's shown text, to a thousandth.
    pub share: f64,
}

impl BrandingPart {
    pub(crate) fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("the branding output is JSON")
    }
}
