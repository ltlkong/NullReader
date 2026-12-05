use std::sync::Mutex;

use image::{ImageFormat, Rgba, RgbaImage};
use serde_json::json;

use super::frames::{FRAMES_WAIT, LAZY_FRAME_WAIT, MOST_FRAMES};
use super::*;

/// How the whole page's capture goes.
#[derive(Clone, Copy, PartialEq)]
enum WholeShot {
    Taken,
    Fails,
    Never,
}

const PAGE: Rgba<u8> = Rgba([255, 255, 255, 255]);
const FRAME: Rgba<u8> = Rgba([0, 0, 255, 255]);

/// A PNG of `width` by `height` pixels of `colour`.
fn png(width: f64, height: f64, colour: Rgba<u8>) -> Vec<u8> {
    let picture = RgbaImage::from_pixel(width as u32, height as u32, colour);
    let mut png = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut png, ImageFormat::Png).unwrap();
    png.into_inner()
}

fn decoded(png: &[u8]) -> RgbaImage {
    image::load_from_memory_with_format(png, ImageFormat::Png)
        .unwrap()
        .into_rgba8()
}

/// A frame as `frames` lists it: mark, address, loaded, lazy, its box.
fn frame(mark: usize, (x, y, width, height): (f64, f64, f64, f64)) -> serde_json::Value {
    json!({
        "mark": mark, "src": format!("https://other.test/{mark}"), "loaded": true, "lazy": false,
        "x": x, "y": y, "width": width, "height": height,
    })
}

/// A page in memory: it records what is asked of it, as `name arg`.
struct FakeCamera {
    calls: Mutex<Vec<String>>,
    /// The page's width and height; its window is 768 high, at the top first.
    width: f64,
    height: f64,
    window: Mutex<f64>,
    whole: WholeShot,
    /// The captures are PNGs: the page white, what the window shows of a frame blue.
    pngs: bool,
    /// The images the picture holds never arrive.
    images_never: bool,
    /// The script by this name finds the page gone to another document.
    moved_at: Option<&'static str>,
    window_fails: bool,
    top_fails: bool,
    /// The frames listed, and those that show an error page.
    frames: Vec<serde_json::Value>,
    failed: Vec<String>,
    /// Which frames show an error page cannot be told.
    failed_frames_fail: bool,
    /// The lazy frames never come.
    lazy_never: bool,
    /// The captures of frames' pieces that fail before one is taken, and the one from which none
    /// comes.
    piece_fails: Mutex<usize>,
    pieces_never_from: Option<usize>,
}

impl FakeCamera {
    fn high(height: f64) -> Self {
        Self {
            calls: Mutex::default(),
            width: 1350.0,
            height,
            window: Mutex::new(0.0),
            whole: WholeShot::Taken,
            pngs: false,
            images_never: false,
            moved_at: None,
            window_fails: false,
            top_fails: false,
            frames: Vec::new(),
            failed: Vec::new(),
            failed_frames_fail: false,
            lazy_never: false,
            piece_fails: Mutex::new(0),
            pieces_never_from: None,
        }
    }

    /// A page 600 wide and `height` high drawn as PNGs, with `frames`.
    fn framed(height: f64, frames: Vec<serde_json::Value>) -> Self {
        Self {
            width: 600.0,
            pngs: true,
            frames,
            ..Self::high(height)
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn call(&self, call: String) {
        self.calls.lock().unwrap().push(call);
    }

    /// The frames' pieces captured.
    fn pieces(&self) -> Vec<String> {
        // The first capture not beyond the window is the window's screen.
        let shots: Vec<_> = self
            .calls()
            .into_iter()
            .filter(|c| c.starts_with("window"))
            .collect();
        shots[1..].to_vec()
    }
}

/// The function a script calls, and what it calls it with.
fn called(script: &str) -> (&str, &str) {
    let (_, call) = script.rsplit_once(").").expect("a call of the script");
    let (name, arg) = call.split_once('(').unwrap();
    (name, arg.trim_end_matches(')'))
}

#[async_trait]
impl Camera for FakeCamera {
    async fn run(&self, script: &str) -> Result<serde_json::Value, ScrapeError> {
        let (name, arg) = called(script);
        self.call(format!("{name} {arg}").trim_end().to_string());
        if self.moved_at == Some(name) {
            return Err(ScrapeError::Moved(name.into()));
        }
        let top = *self.window.lock().unwrap();
        Ok(match name {
            "images" if self.images_never => std::future::pending().await,
            "arrived" if self.lazy_never => std::future::pending().await,
            "dress" => json!({
                "x": 0.0, "y": top, "width": self.width, "view": 768.0, "height": self.height, "hidden": 2,
            }),
            "frames" => json!({ "marker": "data-nr-f", "frames": self.frames }),
            "frame" => {
                let mark: usize = arg.parse().unwrap();
                let listed = &self.frames[mark];
                json!({
                    "x": listed["x"], "y": listed["y"].as_f64().unwrap() - top,
                    "width": listed["width"], "height": listed["height"], "top": top, "view": 768.0,
                })
            }
            _ => json!(0),
        })
    }

    async fn to(&self, top: f64) -> Result<(), String> {
        self.call(format!("to {top}"));
        if self.top_fails {
            return Err("the page went away".into());
        }
        *self.window.lock().unwrap() = top.clamp(0.0, (self.height - 768.0).max(0.0));
        Ok(())
    }

    async fn capture(&self, clip: Clip, beyond_view: bool) -> Result<Vec<u8>, ScrapeError> {
        let what = if beyond_view { "whole" } else { "window" };
        self.call(format!(
            "{what} {},{} {}x{}",
            clip.x, clip.y, clip.width, clip.height
        ));
        if beyond_view {
            return match self.whole {
                WholeShot::Taken if self.pngs => Ok(png(clip.width, clip.height, PAGE)),
                WholeShot::Taken => Ok(b"whole".to_vec()),
                WholeShot::Fails => Err(ScrapeError::engine("screenshot", "too big")),
                WholeShot::Never => std::future::pending().await,
            };
        }
        if self.window_fails {
            return Err(ScrapeError::engine("screenshot", "gone"));
        }
        let pieces = self.pieces().len();
        if pieces > 0 {
            if self.pieces_never_from.is_some_and(|from| pieces > from) {
                return std::future::pending().await;
            }
            let mut fails = self.piece_fails.lock().unwrap();
            if *fails > 0 {
                *fails -= 1;
                return Err(ScrapeError::engine("screenshot", "between two drawings"));
            }
            return Ok(png(clip.width, clip.height, FRAME));
        }
        Ok(if self.pngs {
            png(clip.width, clip.height, PAGE)
        } else {
            b"window".to_vec()
        })
    }

    async fn failed_frames(&self, attribute: &str) -> Result<Vec<String>, String> {
        self.call(format!("failed {attribute}"));
        if self.failed_frames_fail {
            return Err("the frame tree was not read".into());
        }
        Ok(self.failed.clone())
    }
}

#[tokio::test(start_paused = true)]
async fn a_tall_page_is_shot_whole_after_its_window_made_ready_and_dressed() {
    let camera = FakeCamera::high(5_000.0);
    let started = Instant::now();
    let png = screenshot(&camera).await.unwrap();
    assert_eq!(&png[..], b"whole", "no frames: the picture as captured");
    assert_eq!(
        camera.calls(),
        [
            "frames",
            "unmark",
            "ask 30000",
            "to 0",
            "images 30000",
            "dress",
            "window 0,0 1350x768",
            "whole 0,0 1350x5000",
            "frames",
            "unmark",
            "undress",
        ]
    );
    assert_eq!(started.elapsed(), Duration::ZERO, "nothing waited");
}

#[tokio::test(start_paused = true)]
async fn a_page_is_shot_at_most_30000_px_high() {
    let camera = FakeCamera::high(100_000.0);
    screenshot(&camera).await.unwrap();
    assert!(camera.calls().contains(&"whole 0,0 1350x30000".to_string()));
}

#[tokio::test(start_paused = true)]
async fn a_page_no_taller_than_its_window_is_its_window() {
    let camera = FakeCamera::high(500.0);
    let png = screenshot(&camera).await.unwrap();
    assert_eq!(&png[..], b"window");
    let calls = camera.calls();
    assert!(calls.contains(&"window 0,0 1350x500".to_string()));
    assert!(!calls.iter().any(|c| c.starts_with("whole")), "{calls:?}");
}

#[tokio::test(start_paused = true)]
async fn a_whole_shot_that_does_not_come_in_15_s_leaves_the_window() {
    let camera = FakeCamera {
        whole: WholeShot::Never,
        ..FakeCamera::high(5_000.0)
    };
    let started = Instant::now();
    let png = screenshot(&camera).await.unwrap();
    assert_eq!(&png[..], b"window");
    assert_eq!(started.elapsed(), Duration::from_secs(15));
    assert_eq!(camera.calls().last().unwrap(), "undress");
}

#[tokio::test(start_paused = true)]
async fn a_whole_shot_that_fails_leaves_the_window_at_once() {
    let camera = FakeCamera {
        whole: WholeShot::Fails,
        ..FakeCamera::high(5_000.0)
    };
    let started = Instant::now();
    let png = screenshot(&camera).await.unwrap();
    assert_eq!(&png[..], b"window");
    assert_eq!(started.elapsed(), Duration::ZERO);
    assert_eq!(camera.calls().last().unwrap(), "undress");
}

#[tokio::test(start_paused = true)]
async fn images_that_never_arrive_are_waited_for_3_s_at_most() {
    let camera = FakeCamera {
        images_never: true,
        ..FakeCamera::high(5_000.0)
    };
    let started = Instant::now();
    let png = screenshot(&camera).await.unwrap();
    assert_eq!(&png[..], b"whole");
    assert_eq!(started.elapsed(), Duration::from_secs(3));
}

#[tokio::test(start_paused = true)]
async fn a_window_not_taken_to_the_top_fails_the_shot() {
    let camera = FakeCamera {
        top_fails: true,
        ..FakeCamera::high(5_000.0)
    };
    let err = screenshot(&camera).await.unwrap_err();
    assert!(
        err.to_string().contains("the window to the page's top"),
        "{err}"
    );
    let calls = camera.calls();
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("window") || c.starts_with("whole")),
        "nothing shot: {calls:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_gone_to_another_document_is_shot_again_by_its_caller() {
    for at in ["ask", "images", "dress"] {
        let camera = FakeCamera {
            moved_at: Some(at),
            ..FakeCamera::high(5_000.0)
        };
        let err = screenshot(&camera).await.unwrap_err();
        assert!(matches!(err, ScrapeError::Moved(_)), "{at}: {err:?}");
        let calls = camera.calls();
        assert!(
            !calls
                .iter()
                .any(|c| c.starts_with("window") || c.starts_with("whole")),
            "{at}: nothing shot: {calls:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_window_the_tool_cannot_shoot_fails_the_shot_undressed() {
    let camera = FakeCamera {
        window_fails: true,
        ..FakeCamera::high(5_000.0)
    };
    let err = screenshot(&camera).await.unwrap_err();
    assert!(!matches!(err, ScrapeError::Moved(_)));
    let calls = camera.calls();
    assert!(!calls.iter().any(|c| c.starts_with("whole")), "{calls:?}");
    assert_eq!(calls.last().unwrap(), "undress");
}

#[test]
fn the_script_is_called_as_one_expression() {
    let script = call("ask", &LOWEST_PX.to_string());
    assert!(script.starts_with("(//"), "the script's comments open it");
    assert!(
        script.ends_with("})).ask(30000)"),
        "{}",
        &script[script.len() - 20..]
    );
    assert!(call("dress", "").ends_with("})).dress()"));
}

#[tokio::test(start_paused = true)]
async fn a_frame_of_another_site_is_laid_in_where_the_window_shows_it() {
    // One in the window at the top (drawn already), one far down.
    let camera = FakeCamera::framed(
        3_000.0,
        vec![
            frame(0, (100.0, 100.0, 400.0, 300.0)),
            frame(1, (100.0, 2_000.0, 400.0, 300.0)),
        ],
    );
    let started = Instant::now();
    let picture = decoded(&screenshot(&camera).await.unwrap());
    assert_eq!(started.elapsed(), Duration::ZERO, "nothing waited");
    assert_eq!((picture.width(), picture.height()), (600, 3_000));
    assert_eq!(*picture.get_pixel(150, 2_100), FRAME, "laid in at its box");
    assert_eq!(
        *picture.get_pixel(150, 200),
        PAGE,
        "the one in the window as drawn"
    );
    assert_eq!(*picture.get_pixel(99, 2_100), PAGE);
    assert_eq!(*picture.get_pixel(500, 2_100), PAGE);
    let calls = camera.calls();
    let laying = calls
        .iter()
        .position(|c| c == "whole 0,0 600x3000")
        .unwrap();
    assert_eq!(
        calls[laying + 1..],
        [
            "frames",
            "failed data-nr-f",
            "to 2000",
            "hidePinned",
            "to 2000",
            "frame 1",
            "window 100,2000 400x300",
            "showPinned",
            "to 0",
            "unmark",
            "undress",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_frame_taller_than_the_window_is_shot_in_window_high_pieces() {
    let camera = FakeCamera::framed(5_000.0, vec![frame(0, (0.0, 1_500.0, 600.0, 1_000.0))]);
    let picture = decoded(&screenshot(&camera).await.unwrap());
    assert_eq!(
        camera.pieces(),
        ["window 0,1500 600x768", "window 0,2268 600x232"]
    );
    assert_eq!(*picture.get_pixel(10, 1_500), FRAME);
    assert_eq!(*picture.get_pixel(599, 2_499), FRAME);
    assert_eq!(*picture.get_pixel(10, 2_500), PAGE);
}

#[tokio::test(start_paused = true)]
async fn a_frame_is_cut_at_the_pictures_edges() {
    // A page past the tallest picture: a frame across its foot is laid in to the picture's last
    // row.
    let camera = FakeCamera {
        width: 200.0,
        ..FakeCamera::framed(40_000.0, vec![frame(0, (0.0, 29_900.0, 200.0, 300.0))])
    };
    let picture = decoded(&screenshot(&camera).await.unwrap());
    assert_eq!(picture.height(), 30_000);
    assert_eq!(camera.pieces(), ["window 0,29900 200x100"]);
    assert_eq!(*picture.get_pixel(10, 29_999), FRAME);
}

#[tokio::test(start_paused = true)]
async fn frames_not_loaded_or_showing_an_error_page_are_left_out_and_12_laid_in_at_most() {
    let mut frames: Vec<_> = (0..16)
        .map(|n| frame(n, (0.0, 1_000.0 + 400.0 * n as f64, 300.0, 200.0)))
        .collect();
    frames[0]["loaded"] = json!(false);
    let camera = FakeCamera {
        failed: vec!["1".into(), "2".into()],
        ..FakeCamera::framed(9_000.0, frames)
    };
    let picture = decoded(&screenshot(&camera).await.unwrap());
    let pieces = camera.pieces();
    assert_eq!(pieces.len(), MOST_FRAMES);
    assert_eq!(
        pieces[0], "window 0,2200 300x200",
        "the first loaded and shown"
    );
    assert_eq!(*picture.get_pixel(10, 1_100), PAGE, "not loaded");
    assert_eq!(*picture.get_pixel(10, 1_500), PAGE, "an error page");
    assert_eq!(*picture.get_pixel(10, 2_300), FRAME);
    assert_eq!(
        *picture.get_pixel(10, 1_000 + 400 * 14 + 100),
        FRAME,
        "the twelfth"
    );
    assert_eq!(
        *picture.get_pixel(10, 1_000 + 400 * 15 + 100),
        PAGE,
        "past twelve"
    );
}

#[tokio::test(start_paused = true)]
async fn the_frames_take_6_s_at_most_and_what_was_laid_in_goes_out() {
    let camera = FakeCamera {
        pieces_never_from: Some(1),
        ..FakeCamera::framed(
            5_000.0,
            vec![
                frame(0, (0.0, 1_000.0, 300.0, 200.0)),
                frame(1, (0.0, 2_000.0, 300.0, 200.0)),
                frame(2, (0.0, 3_000.0, 300.0, 200.0)),
            ],
        )
    };
    let started = Instant::now();
    let picture = decoded(&screenshot(&camera).await.unwrap());
    assert_eq!(started.elapsed(), FRAMES_WAIT);
    assert_eq!(
        *picture.get_pixel(10, 1_100),
        FRAME,
        "laid in before the time ran out"
    );
    assert_eq!(*picture.get_pixel(10, 2_100), PAGE);
    assert_eq!(*picture.get_pixel(10, 3_100), PAGE);
    let calls = camera.calls();
    assert!(!calls.contains(&"frame 2".to_string()), "{calls:?}");
    assert_eq!(
        calls[calls.len() - 4..],
        ["showPinned", "to 0", "unmark", "undress"]
    );
}

#[tokio::test(start_paused = true)]
async fn a_piece_that_fails_leaves_its_frame_out() {
    let frames = vec![
        frame(0, (0.0, 1_000.0, 300.0, 200.0)),
        frame(1, (0.0, 2_000.0, 300.0, 200.0)),
    ];
    let camera = FakeCamera {
        piece_fails: Mutex::new(1),
        ..FakeCamera::framed(5_000.0, frames)
    };
    let picture = decoded(&screenshot(&camera).await.unwrap());
    assert_eq!(
        *picture.get_pixel(10, 1_100),
        PAGE,
        "left as the page drew it, not tried again"
    );
    assert_eq!(*picture.get_pixel(10, 2_100), FRAME, "the next laid in");
    assert_eq!(camera.pieces().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn frames_whose_error_page_cannot_be_told_are_all_left_out() {
    let camera = FakeCamera {
        failed_frames_fail: true,
        ..FakeCamera::framed(
            5_000.0,
            vec![
                frame(0, (0.0, 1_000.0, 300.0, 200.0)),
                frame(1, (0.0, 2_000.0, 300.0, 200.0)),
            ],
        )
    };
    let picture = decoded(&screenshot(&camera).await.unwrap());
    assert!(camera.pieces().is_empty());
    assert_eq!(*picture.get_pixel(10, 1_100), PAGE);
    assert_eq!(*picture.get_pixel(10, 2_100), PAGE);
}

#[tokio::test(start_paused = true)]
async fn lazy_frames_are_brought_in_before_the_page_is_made_ready() {
    let mut lazy = frame(0, (0.0, 4_000.0, 300.0, 200.0));
    lazy["loaded"] = json!(false);
    lazy["lazy"] = json!(true);
    let camera = FakeCamera::framed(5_000.0, vec![lazy.clone()]);
    screenshot(&camera).await.unwrap();
    assert_eq!(
        camera.calls()[..5],
        ["frames", "to 4000", "arrived", "unmark", "ask 30000"]
    );

    // Those that never come are waited for 4 s, out of the frames' 6.
    let camera = FakeCamera {
        lazy_never: true,
        ..FakeCamera::framed(5_000.0, vec![lazy, frame(1, (0.0, 2_000.0, 300.0, 200.0))])
    };
    let started = Instant::now();
    let picture = decoded(&screenshot(&camera).await.unwrap());
    assert_eq!(started.elapsed(), LAZY_FRAME_WAIT);
    assert_eq!(
        *picture.get_pixel(10, 2_100),
        FRAME,
        "laid in with the time left"
    );
    assert_eq!(*picture.get_pixel(10, 4_100), PAGE, "not loaded");
}

#[tokio::test(start_paused = true)]
async fn a_page_gone_to_another_document_while_its_frames_are_laid_in_ends_the_shot() {
    let camera = FakeCamera {
        moved_at: Some("frame"),
        ..FakeCamera::framed(5_000.0, vec![frame(0, (0.0, 2_000.0, 300.0, 200.0))])
    };
    let err = screenshot(&camera).await.unwrap_err();
    assert!(matches!(err, ScrapeError::Moved(_)), "{err:?}");
    assert_eq!(camera.calls().last().unwrap(), "undress");
}
