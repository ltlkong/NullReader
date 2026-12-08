//! Pieces laid into the page's picture (a frame's, a scroller's further screen), with the `image`
//! crate (named here alone).

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder, ImageFormat, Rgba, RgbaImage, imageops};

#[cfg(test)]
#[path = "../../../../tests/unit/engine/cdp/shot/compose.rs"]
mod tests;

/// What the rows opened in a picture are: white, as the page's ground.
const OPENED: Rgba<u8> = Rgba([255, 255, 255, 255]);

/// A piece of a picture and where it goes in the page's.
pub(super) struct Piece {
    pub(super) png: Vec<u8>,
    pub(super) left: u32,
    pub(super) top: u32,
}

/// The page's picture opened across its width, for pieces below a row of it: its rows from `at`
/// moved down `by` rows, the rows they leave white.
#[derive(Debug, Clone, Copy)]
pub(super) struct Opened {
    pub(super) at: u32,
    pub(super) by: u32,
}

fn decode(png: &[u8]) -> Result<RgbaImage, image::ImageError> {
    image::load_from_memory_with_format(png, ImageFormat::Png).map(image::DynamicImage::into_rgba8)
}

/// `picture`, opened when `opened` says, with `pieces` put over it, as a PNG; or why it could not
/// be composed.
pub(super) fn compose(
    picture: &[u8],
    opened: Option<Opened>,
    pieces: &[Piece],
) -> Result<Vec<u8>, String> {
    let mut page = decode(picture).map_err(|e| format!("the page's picture: {e}"))?;
    if let Some(opened) = opened {
        page = open(&page, opened);
    }
    for piece in pieces {
        let shot = decode(&piece.png).map_err(|e| format!("a piece: {e}"))?;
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

/// `page` opened as `opened` says, on a canvas as much taller.
fn open(page: &RgbaImage, Opened { at, by }: Opened) -> RgbaImage {
    let (width, height) = page.dimensions();
    let at = at.min(height);
    let mut canvas = RgbaImage::from_pixel(width, height + by, OPENED);
    imageops::replace(
        &mut canvas,
        &*imageops::crop_imm(page, 0, 0, width, at),
        0,
        0,
    );
    imageops::replace(
        &mut canvas,
        &*imageops::crop_imm(page, 0, at, width, height - at),
        0,
        i64::from(at + by),
    );
    canvas
}
