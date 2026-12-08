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

/// Even with a screenshot, no video or audio; fonts always load, a picture or not.
#[test]
fn a_whole_page_leaves_out_media_with_a_picture_and_images_only_without_one() {
    assert_eq!(
        page().left_out(true),
        [RequestKind::Media],
        "a picture shows images"
    );
    let mut unpictured = page().left_out(false);
    unpictured.sort_by_key(|kind| format!("{kind:?}"));
    assert_eq!(unpictured, [RequestKind::Image, RequestKind::Media]);
    assert!(
        !page().left_out(false).contains(&RequestKind::Font),
        "the page lays its text out by its fonts"
    );
    // The least's assets are left out once each.
    assert_eq!(session().left_out(false).len(), LEAST_LEAVES_OUT.len());
}

#[test]
fn only_a_step_that_delivers_the_page_waits_for_it_acts_walks_and_reads_its_frames() {
    assert!(page().delivers_page);
    assert!(!session().delivers_page);
    assert!(!Load::of(Delivers::Reply, Loads::Least).delivers_page);
}
