use super::*;

fn page() -> Load {
    Load::of(Delivers::Page, Loads::Whole)
}

fn session() -> Load {
    Load::of(Delivers::Session, Loads::Least)
}

#[test]
fn the_least_leaves_out_every_asset_and_the_whole_video_and_audio() {
    for asset in [
        RequestKind::Image,
        RequestKind::Media,
        RequestKind::Font,
        RequestKind::Prefetch,
    ] {
        assert!(session().left_out(false).contains(&asset), "{asset:?}");
    }
    assert_eq!(page().leaves_out, [RequestKind::Media]);
}

/// Even with a screenshot, no video or audio.
#[test]
fn a_whole_page_leaves_out_media_with_a_picture_and_images_and_fonts_only_without_one() {
    assert_eq!(
        page().left_out(true),
        [RequestKind::Media],
        "a picture shows images and fonts"
    );
    let mut unpictured = page().left_out(false);
    unpictured.sort_by_key(|kind| format!("{kind:?}"));
    assert_eq!(
        unpictured,
        [RequestKind::Font, RequestKind::Image, RequestKind::Media]
    );
    // The least's assets are left out once each.
    assert_eq!(session().left_out(false).len(), LEAST_LEAVES_OUT.len());
}

#[test]
fn a_step_that_delivers_no_page_runs_no_request_actions_and_no_walk() {
    assert!(!session().request_actions && !session().walks && !session().ready);
    assert!(page().request_actions && page().walks && page().ready);
}

#[test]
fn only_a_delivered_page_is_handed_over_with_its_frames() {
    assert!(page().frames);
    assert!(!session().frames);
    assert!(!Load::of(Delivers::Reply, Loads::Least).frames);
}
