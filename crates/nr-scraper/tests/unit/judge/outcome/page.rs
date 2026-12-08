use super::*;
use crate::judge::judges::judgement;
use strum::VariantArray as _;

#[test]
fn only_a_challenge_nobody_has_to_answer_is_waited_out() {
    for (check, clears) in [
        ("passes-by-itself", true),
        ("submits-itself", true),
        ("captcha", false),
        ("one-button", false),
        ("choose-market", false),
    ] {
        let j = judgement(Means::Challenged, Some(check), None);
        assert!(j.is_challenge() && !j.is_incomplete());
        assert_eq!(j.clears_unattended(), clears, "{check}");
    }
    for &means in Means::VARIANTS {
        let j = judgement(means, None, None);
        assert_eq!(j.is_incomplete(), means == Means::Incomplete, "{means:?}");
        assert_eq!(j.is_challenge(), means == Means::Challenged, "{means:?}");
        assert!(!j.clears_unattended(), "{means:?}: no check");
    }
}

#[test]
fn a_page_opened_when_it_let_the_visitor_in_or_its_own_requests_decided() {
    assert!(Judgement::opens_page(None), "whole");
    for &means in Means::VARIANTS {
        let j = judgement(means, None, None);
        assert_eq!(
            Judgement::opens_page(Some(&j)),
            means == Means::Incomplete,
            "{means:?}"
        );
        let own = Judgement {
            own_requests: true,
            ..j
        };
        assert!(
            Judgement::opens_page(Some(&own)),
            "{means:?} by its own requests"
        );
    }
}
