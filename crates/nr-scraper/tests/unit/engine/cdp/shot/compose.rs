use image::{Rgb, RgbImage, Rgba};

use super::*;

const PAGE: Rgba<u8> = Rgba([255, 255, 255, 255]);
const FRAME: Rgba<u8> = Rgba([0, 0, 255, 255]);

fn png(width: u32, height: u32, colour: Rgba<u8>) -> Vec<u8> {
    let mut png = std::io::Cursor::new(Vec::new());
    RgbaImage::from_pixel(width, height, colour)
        .write_to(&mut png, ImageFormat::Png)
        .unwrap();
    png.into_inner()
}

fn decoded(png: &[u8]) -> RgbaImage {
    decode(png).unwrap()
}

#[test]
fn a_piece_is_laid_into_the_picture_at_its_box() {
    let picture = png(8, 8, PAGE);
    let pieces = [Piece {
        png: png(3, 2, FRAME),
        left: 2,
        top: 5,
    }];
    let composed = decoded(&compose(&picture, &pieces).unwrap());
    assert_eq!((composed.width(), composed.height()), (8, 8));
    for (x, y, pixel) in composed.enumerate_pixels() {
        let inside = (2..5).contains(&x) && (5..7).contains(&y);
        assert_eq!(*pixel, if inside { FRAME } else { PAGE }, "at {x},{y}");
    }
}

#[test]
fn a_piece_is_cut_at_the_pictures_edges_and_any_png_is_taken() {
    // The picture without alpha, as a browser may send it.
    let mut picture = std::io::Cursor::new(Vec::new());
    RgbImage::from_pixel(4, 4, Rgb([255, 255, 255]))
        .write_to(&mut picture, ImageFormat::Png)
        .unwrap();
    let pieces = [Piece {
        png: png(3, 3, FRAME),
        left: 2,
        top: 2,
    }];
    let composed = decoded(&compose(picture.get_ref(), &pieces).unwrap());
    assert_eq!((composed.width(), composed.height()), (4, 4));
    assert_eq!(*composed.get_pixel(3, 3), FRAME);
    assert_eq!(*composed.get_pixel(1, 3), PAGE);
}

#[test]
fn what_is_no_png_is_not_composed() {
    let why = compose(b"window", &[]).unwrap_err();
    assert!(why.starts_with("the page's picture"), "{why}");
    let pieces = [Piece {
        png: b"piece".to_vec(),
        left: 0,
        top: 0,
    }];
    let why = compose(&png(2, 2, PAGE), &pieces).unwrap_err();
    assert!(why.starts_with("a frame's piece"), "{why}");
}
