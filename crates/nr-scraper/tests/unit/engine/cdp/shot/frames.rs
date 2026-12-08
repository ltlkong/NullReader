use super::*;

/// A loaded frame listed with its box in the document.
fn listed(x: f64, y: f64, width: f64, height: f64) -> Listed {
    Listed {
        mark: 0,
        src: "https://other.test/".into(),
        loaded: true,
        lazy: false,
        x,
        y,
        width,
        height,
    }
}

/// A picture 1000 by 5000, the window 1000 by 700 at `top` when shot.
fn picture_and_window(top: f64) -> (Whole, Stand) {
    let whole = Whole {
        png: Vec::new(),
        width: 1_000.0,
        height: 5_000.0,
    };
    let stand = Stand {
        x: 0.0,
        y: top,
        width: 1_000.0,
        view: 700.0,
        height: 9_000.0,
        hidden: 0,
        scroller: None,
    };
    (whole, stand)
}

#[test]
fn a_frame_wholly_in_the_window_as_shot_is_drawn_already() {
    let (whole, stand) = picture_and_window(0.0);
    assert_eq!(
        fitted_into(listed(10.0, 10.0, 300.0, 200.0), &whole, &stand),
        None
    );
    // Partly below the window: laid in whole.
    let fitted = fitted_into(listed(10.0, 600.0, 300.0, 200.0), &whole, &stand).unwrap();
    assert_eq!(
        (fitted.left, fitted.top, fitted.width, fitted.rows),
        (10, 600, 300, 200)
    );
    // The window stood lower when shot: what it showed there is drawn.
    let (whole, stand) = picture_and_window(1_000.0);
    assert_eq!(
        fitted_into(listed(10.0, 1_100.0, 300.0, 200.0), &whole, &stand),
        None
    );
    assert!(fitted_into(listed(10.0, 100.0, 300.0, 200.0), &whole, &stand).is_some());
}

#[test]
fn a_frame_is_fitted_to_whole_pixels_within_the_picture() {
    let (whole, stand) = picture_and_window(0.0);
    let fitted = fitted_into(listed(-20.4, 4_900.6, 1_100.0, 300.0), &whole, &stand).unwrap();
    assert_eq!(
        (fitted.left, fitted.top, fitted.width, fitted.rows),
        (0, 4_901, 1_000, 99),
        "cut at the picture's left, right and foot"
    );
    assert_eq!(
        fitted_into(listed(10.0, 5_000.0, 300.0, 200.0), &whole, &stand),
        None,
        "below it"
    );
}

#[test]
fn a_piece_is_the_frames_rows_the_window_shows_where_it_stands() {
    let (whole, stand) = picture_and_window(0.0);
    let frame = fitted_into(listed(10.0, 1_000.0, 300.0, 1_000.0), &whole, &stand).unwrap();
    // The window taken to the frame's top.
    let at = InWindow {
        y: 0.0,
        top: 1_000.0,
        view: 700.0,
    };
    let (clip, last) = piece(&frame, 0, &at).unwrap();
    assert_eq!(
        (clip.x, clip.y, clip.width, clip.height, last),
        (10.0, 1_000.0, 300.0, 700.0, 700)
    );
    // The rest, with what the scroll brought in above moving the frame down by 40.
    let at = InWindow {
        y: -660.0,
        top: 1_700.0,
        view: 700.0,
    };
    let (clip, last) = piece(&frame, 700, &at).unwrap();
    assert_eq!((clip.y, clip.height, last), (1_740.0, 300.0, 1_000));
    // A window that stopped below the rows asked for shows none of them.
    let at = InWindow {
        y: -760.0,
        top: 1_760.0,
        view: 700.0,
    };
    assert_eq!(piece(&frame, 700, &at), None);
}
