use super::*;

#[test]
fn a_document_not_judged_is_the_scrapers_failure_saying_why() {
    let failure = unjudged(&Unjudged::Tokenizer("ambiguous markup".into()));
    assert_eq!(failure.reason, FailureReason::Engine);
    assert_eq!(failure.blame(), nr_shared::model::Blame::Service);
    assert!(
        failure
            .message
            .contains("could not be tokenized: ambiguous markup")
    );
}
