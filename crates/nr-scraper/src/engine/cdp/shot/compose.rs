//! The frames' pieces laid into the page's picture, with the `image` crate (named here alone).

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder, ImageFormat, RgbaImage, imageops};

#[cfg(test)]
#[path = "../../../../tests/unit/engine/cdp/shot/compose.rs"]
mod tests;

/// A piece of a frame's picture and where it goes in the page's.
pub(super) struct Piece {
    pub(super) png: Vec<u8>,
    pub(super) left: u32,
    pub(super) top: u32,
}

fn decode(png: &[u8]) -> Result<RgbaImage, image::ImageError> {
    image::load_from_memory_with_format(png, ImageFormat::Png).map(image::DynamicImage::into_rgba8)
}

/// `picture` with `pieces` put over it, as a PNG; or why it could not be composed.
pub(super) fn compose(picture: &[u8], pieces: &[Piece]) -> Result<Vec<u8>, String> {
    let mut page = decode(picture).map_err(|e| format!("the page's picture: {e}"))?;
    for piece in pieces {
        let shot = decode(&piece.png).map_err(|e| format!("a frame's piece: {e}"))?;
        imageops::replace(
            &mut page,
            &shot,
            i64::from(piece.left),
            i64::from(piece.top),
        );
    }
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Adaptive)
        .write_image(
            page.as_raw(),
            page.width(),
            page.height(),
            ExtendedColorType::Rgba8,
        )
        .map_err(|e| format!("the picture: {e}"))?;
    Ok(png)
}
