use std::sync::Mutex;

use image::{ImageFormat, Rgba, RgbaImage};
use serde_json::json;

use super::frames::{FRAMES_WAIT, LAZY_FRAME_WAIT, MOST_FRAMES};
use super::screens::MOST_FURTHER_SCREENS;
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
const BELOW: Rgba<u8> = Rgba([0, 128, 0, 255]);

/// A PNG of `width` by `height` pixels of `colour`.
fn png(width: f64, height: f64, colour: Rgba<u8>) -> Vec<u8> {
    written(RgbaImage::from_pixel(width as u32, height as u32, colour))
}

fn written(picture: RgbaImage) -> Vec<u8> {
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

/// A shot's time that never runs out in a test.
fn far() -> Instant {
    Instant::now() + Duration::from_secs(3600)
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
    /// The shot's script cannot move the window.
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
    /// The captures of pieces after this many fail.
    pieces_fail_from: Option<usize>,
    /// The page's own scroller as `dress` tells it (`x`, `y`, `width`, `height`, `content`), how far
    /// down it moves at most, and whether its moves never come.
    scroller: Option<(f64, f64, f64, f64, f64)>,
    scrolls_to: f64,
    screens_never: bool,
    /// The window's screen is drawn from this row down in the colour of what lies below the box.
    below_from: Option<u32>,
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
            pieces_fail_from: None,
            scroller: None,
            scrolls_to: 0.0,
            screens_never: false,
            below_from: None,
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
            "screen" if self.screens_never => std::future::pending().await,
            "dress" => json!({
                "x": 0.0, "y": top, "width": self.width, "view": 768.0, "height": self.height, "hidden": 2,
                "scroller": self.scroller.map(|(x, y, width, height, content)| json!({
                    "x": x, "y": y, "width": width, "height": height, "content": content,
                })),
            }),
            "screen" => json!(arg.parse::<f64>().unwrap().min(self.scrolls_to)),
            // The window moved at once by the shot's script, no further than the page's end.
            "to" if self.top_fails => {
                return Err(ScrapeError::engine("screenshot", "the page went away"));
            }
            "to" => {
                let to = arg
                    .parse::<f64>()
                    .unwrap()
                    .clamp(0.0, (self.height - 768.0).max(0.0));
                *self.window.lock().unwrap() = to;
                json!(to)
            }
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
            if self.pieces_fail_from.is_some_and(|from| pieces > from) {
                return Err(ScrapeError::engine("screenshot", "the target closed"));
            }
            let mut fails = self.piece_fails.lock().unwrap();
            if *fails > 0 {
                *fails -= 1;
                return Err(ScrapeError::engine("screenshot", "between two drawings"));
            }
            return Ok(png(clip.width, clip.height, FRAME));
        }
        Ok(if self.pngs {
            written(RgbaImage::from_fn(
                clip.width as u32,
                clip.height as u32,
                |_, y| match self.below_from {
                    Some(from) if y >= from => BELOW,
                    _ => PAGE,
                },
            ))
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
    let png = screenshot(&camera, far()).await.unwrap();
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
    screenshot(&camera, far()).await.unwrap();
    assert!(camera.calls().contains(&"whole 0,0 1350x30000".to_string()));
}

#[tokio::test(start_paused = true)]
async fn a_page_no_taller_than_its_window_is_its_window() {
    let camera = FakeCamera::high(500.0);
    let png = screenshot(&camera, far()).await.unwrap();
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
    let png = screenshot(&camera, far()).await.unwrap();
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
    let png = screenshot(&camera, far()).await.unwrap();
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
    let png = screenshot(&camera, far()).await.unwrap();
    assert_eq!(&png[..], b"whole");
    assert_eq!(started.elapsed(), Duration::from_secs(3));
}

#[tokio::test(start_paused = true)]
async fn a_window_not_taken_to_the_top_fails_the_shot() {
    let camera = FakeCamera {
        top_fails: true,
        ..FakeCamera::high(5_000.0)
    };
    let err = screenshot(&camera, far()).await.unwrap_err();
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

/// The page was walked before its picture: the window is moved at once by the shot's own script,
/// to the top, to each frame's pieces and back, never by the hand's wheel.
#[tokio::test(start_paused = true)]
async fn the_window_is_moved_at_once_by_the_shots_script() {
    let camera = FakeCamera::framed(3_000.0, vec![frame(0, (100.0, 2_000.0, 400.0, 300.0))]);
    // The walk left the window down the page.
    *camera.window.lock().unwrap() = 1_200.0;
    let started = Instant::now();
    screenshot(&camera, far()).await.unwrap();
    assert_eq!(started.elapsed(), Duration::ZERO, "nothing waited");
    let calls = camera.calls();
    let moves: Vec<_> = calls.iter().filter(|c| c.starts_with("to ")).collect();
    assert_eq!(moves, ["to 0", "to 2000", "to 2000", "to 0"], "{calls:?}");
    assert!(
        calls.contains(&"window 0,0 600x768".to_string()),
        "the window's screen shot at the top: {calls:?}"
    );
    assert_eq!(
        *camera.window.lock().unwrap(),
        0.0,
        "back where it was shot"
    );
    assert!(
        call("to", "0").ends_with("})).to(0)"),
        "a call of the shot's script"
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_gone_to_another_document_is_shot_again_by_its_caller() {
    for at in ["ask", "to", "images", "dress"] {
        let camera = FakeCamera {
            moved_at: Some(at),
            ..FakeCamera::high(5_000.0)
        };
        let err = screenshot(&camera, far()).await.unwrap_err();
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
    let err = screenshot(&camera, far()).await.unwrap_err();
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
    let picture = decoded(&screenshot(&camera, far()).await.unwrap());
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
    let picture = decoded(&screenshot(&camera, far()).await.unwrap());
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
    let picture = decoded(&screenshot(&camera, far()).await.unwrap());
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
    let picture = decoded(&screenshot(&camera, far()).await.unwrap());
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
    let picture = decoded(&screenshot(&camera, far()).await.unwrap());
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
    let picture = decoded(&screenshot(&camera, far()).await.unwrap());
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
    let picture = decoded(&screenshot(&camera, far()).await.unwrap());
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
    screenshot(&camera, far()).await.unwrap();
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
    let picture = decoded(&screenshot(&camera, far()).await.unwrap());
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
    let err = screenshot(&camera, far()).await.unwrap_err();
    assert!(matches!(err, ScrapeError::Moved(_)), "{err:?}");
    assert_eq!(camera.calls().last().unwrap(), "undress");
}

/// The shot is one with its scrape: a whole shot that does not come before the step's time is up
/// fails the step, with no window's screen in its place.
#[tokio::test(start_paused = true)]
async fn a_whole_shot_cut_by_the_steps_time_fails_the_step() {
    let camera = FakeCamera {
        whole: WholeShot::Never,
        ..FakeCamera::high(5_000.0)
    };
    let started = Instant::now();
    let until = started + Duration::from_secs(5);
    let ScrapeError::Failed(failure) = screenshot(&camera, until).await.unwrap_err() else {
        panic!("the shot not made in time is the step's failure");
    };
    assert_eq!(failure.reason, FailureReason::Timeout);
    assert!(
        failure.message.contains("screenshot"),
        "{}",
        failure.message
    );
    assert_eq!(
        started.elapsed(),
        Duration::from_secs(5),
        "nothing waits past it"
    );
}

/// Images that never arrive are waited for no longer than the step's time either.
#[tokio::test(start_paused = true)]
async fn images_are_waited_for_no_longer_than_the_steps_time() {
    let camera = FakeCamera {
        images_never: true,
        ..FakeCamera::high(5_000.0)
    };
    let started = Instant::now();
    let until = started + Duration::from_secs(1);
    assert!(screenshot(&camera, until).await.is_err());
    assert_eq!(started.elapsed(), Duration::from_secs(1));
}

/// A page 600 wide that scrolls in an element: its box 400 by 600, 100 from the window's left and
/// top, over `content` of content; the window's rows below the box (700 to 768) drawn apart.
fn scrolling(content: f64) -> FakeCamera {
    FakeCamera {
        scroller: Some((100.0, 100.0, 400.0, 600.0, content)),
        scrolls_to: content - 600.0,
        below_from: Some(700),
        ..FakeCamera::framed(768.0, Vec::new())
    }
}

/// The captures of the scroller's screens and the moves before them, as asked.
fn screens(camera: &FakeCamera) -> Vec<String> {
    let calls = camera.calls();
    let window = calls
        .iter()
        .position(|c| c.starts_with("window 0,0"))
        .unwrap();
    calls[window + 1..].to_vec()
}

#[tokio::test(start_paused = true)]
async fn a_page_that_scrolls_in_an_element_has_its_screens_laid_below_the_window() {
    let camera = scrolling(2_000.0);
    let started = Instant::now();
    let picture = decoded(&screenshot(&camera, far()).await.unwrap());
    assert_eq!(started.elapsed(), Duration::ZERO, "nothing waited");
    assert_eq!(
        screens(&camera),
        [
            "hidePinned",
            "screen 600",
            "window 100,100 400x600",
            "screen 1200",
            "window 100,100 400x600",
            "screen 1800",
            "window 100,100 400x600",
            "showPinned",
            "undress",
        ],
        "a box at a time; the last move stops where the scroller ends, 1400 down"
    );
    // Its content ends 2100 down the page as it would flow: 1400 below the box's foot.
    assert_eq!((picture.width(), picture.height()), (600, 768 + 1_400));
    assert_eq!(*picture.get_pixel(150, 699), PAGE, "the window's screen");
    assert_eq!(*picture.get_pixel(150, 700), FRAME, "below the box");
    assert_eq!(
        *picture.get_pixel(499, 2_099),
        FRAME,
        "to where the content ends"
    );
    assert_eq!(*picture.get_pixel(50, 1_000), PAGE, "beside the screens");
    assert_eq!(*picture.get_pixel(550, 1_000), PAGE);
    assert_eq!(
        *picture.get_pixel(10, 700),
        PAGE,
        "the rows below the box moved"
    );
    assert_eq!(*picture.get_pixel(10, 2_100), BELOW, "below the screens");
    assert_eq!(*picture.get_pixel(10, 2_167), BELOW);
}

#[tokio::test(start_paused = true)]
async fn the_last_screen_is_cut_where_the_content_ends() {
    // The scroller goes further than its content told at its top (a list that grew).
    let camera = FakeCamera {
        scrolls_to: 3_000.0,
        ..scrolling(2_000.0)
    };
    let picture = decoded(&screenshot(&camera, far()).await.unwrap());
    let screens = screens(&camera);
    assert_eq!(
        screens[screens.len() - 4..],
        [
            "screen 1800",
            "window 100,100 400x200",
            "showPinned",
            "undress"
        ]
    );
    assert_eq!(picture.height(), 768 + 1_400);
    assert_eq!(*picture.get_pixel(150, 2_099), FRAME);
    assert_eq!(*picture.get_pixel(10, 2_100), BELOW);
}

#[tokio::test(start_paused = true)]
async fn a_scroller_gets_8_further_screens_at_most() {
    let camera = scrolling(100_000.0);
    let picture = decoded(&screenshot(&camera, far()).await.unwrap());
    assert_eq!(camera.pieces().len(), MOST_FURTHER_SCREENS as usize);
    assert_eq!(picture.height(), 768 + 8 * 600);
    let screens = screens(&camera);
    assert!(screens.contains(&"screen 4800".to_string()), "{screens:?}");
    assert!(!screens.contains(&"screen 5400".to_string()), "{screens:?}");
}

#[tokio::test(start_paused = true)]
async fn a_screen_that_cannot_be_shot_leaves_the_picture_with_those_laid_in() {
    let camera = FakeCamera {
        pieces_fail_from: Some(1),
        ..scrolling(2_000.0)
    };
    let picture = decoded(&screenshot(&camera, far()).await.unwrap());
    assert_eq!(picture.height(), 768 + 600, "the first screen laid in");
    assert_eq!(*picture.get_pixel(150, 1_299), FRAME);
    assert_eq!(*picture.get_pixel(10, 1_300), BELOW);
    let screens = screens(&camera);
    assert!(
        !screens.contains(&"screen 1800".to_string()),
        "not tried again, nor on: {screens:?}"
    );
    assert_eq!(screens[screens.len() - 2..], ["showPinned", "undress"]);

    // None shot: the window's screen as captured.
    let camera = FakeCamera {
        pieces_fail_from: Some(0),
        ..scrolling(2_000.0)
    };
    let picture = decoded(&screenshot(&camera, far()).await.unwrap());
    assert_eq!(picture.height(), 768);
    assert_eq!(*picture.get_pixel(10, 700), BELOW);
}

#[tokio::test(start_paused = true)]
async fn screens_that_cannot_be_put_together_leave_the_window() {
    let camera = FakeCamera {
        scroller: Some((0.0, 0.0, 1350.0, 768.0, 2_000.0)),
        scrolls_to: 1_232.0,
        ..FakeCamera::high(768.0)
    };
    let png = screenshot(&camera, far()).await.unwrap();
    assert_eq!(
        &png[..],
        b"window",
        "its window's screen is no PNG to put them in"
    );
    assert_eq!(camera.pieces().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_page_that_scrolls_in_an_element_is_never_shot_whole() {
    // Facebook's: the document a little taller than the window, its content in a box over it.
    let camera = FakeCamera {
        scroller: Some((0.0, 0.0, 1350.0, 768.0, 3_000.0)),
        scrolls_to: 2_232.0,
        ..FakeCamera::high(806.0)
    };
    screenshot(&camera, far()).await.unwrap();
    let calls = camera.calls();
    assert!(!calls.iter().any(|c| c.starts_with("whole")), "{calls:?}");
    assert!(calls.contains(&"screen 768".to_string()), "{calls:?}");
}

#[tokio::test(start_paused = true)]
async fn a_page_gone_to_another_document_while_its_screens_are_shot_ends_the_shot() {
    let camera = FakeCamera {
        moved_at: Some("screen"),
        ..scrolling(2_000.0)
    };
    let err = screenshot(&camera, far()).await.unwrap_err();
    assert!(matches!(err, ScrapeError::Moved(_)), "{err:?}");
    assert_eq!(camera.calls().last().unwrap(), "undress");
}

/// The screens are bounded by the step's time as the rest of the shot is.
#[tokio::test(start_paused = true)]
async fn screens_cut_by_the_steps_time_fail_the_step() {
    let camera = FakeCamera {
        screens_never: true,
        ..scrolling(2_000.0)
    };
    let started = Instant::now();
    let until = started + Duration::from_secs(5);
    let ScrapeError::Failed(failure) = screenshot(&camera, until).await.unwrap_err() else {
        panic!("the shot not made in time is the step's failure");
    };
    assert_eq!(failure.reason, FailureReason::Timeout);
    assert_eq!(started.elapsed(), Duration::from_secs(5));
}
