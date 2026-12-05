use super::*;

#[test]
fn a_failure_of_the_scrapers_own_passes_through() {
    let err = ScrapeError::Failed(Failure::new(FailureReason::RenderFailed, "shell"));
    let at = Attempt {
        used_proxy: true,
        ..Attempt::default()
    };
    let f = err.failure(at);
    assert_eq!(f.reason, FailureReason::RenderFailed);
    let f = ScrapeError::network(NetError::Connect, "refused").failure(at);
    assert_eq!(f.reason, FailureReason::Connect);
}
