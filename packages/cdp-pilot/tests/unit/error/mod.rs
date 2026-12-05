use super::*;

#[test]
fn a_method_the_browser_lacks_is_unsupported_and_kept_apart_from_a_refusal() {
    let lacks = CdpError::Chrome(chromey::types::Error {
        code: -32601,
        message: "'Page.captureSnapshot' wasn't found".into(),
    });
    assert!(matches!(
        Error::from(lacks),
        Error::Unsupported(m) if m == "'Page.captureSnapshot' wasn't found"
    ));
    let refused = CdpError::Chrome(chromey::types::Error {
        code: -32000,
        message: "DOM Error while querying".into(),
    });
    assert!(matches!(
        Error::from(refused),
        Error::Refused { code: -32000, .. }
    ));
}

#[test]
fn a_command_naming_what_is_no_more_is_gone_and_a_node_drawn_nowhere_has_no_box() {
    let refusal = |message: &str| {
        Error::from(CdpError::Chrome(chromey::types::Error {
            code: -32000,
            message: message.into(),
        }))
    };
    for gone in [
        "No node with given id found",
        "Could not find node with given id",
        "No target with given id found",
    ] {
        assert!(matches!(refusal(gone), Error::Gone(m) if m == gone));
    }
    for none in [
        "Could not compute content quads.",
        "Could not compute box model.",
    ] {
        assert!(matches!(refusal(none), Error::Element(m) if m == none));
    }
}

#[test]
fn a_command_whose_document_the_page_left_is_moved() {
    for message in [
        "Cannot find context with specified id",
        "Execution context was destroyed.",
        "Inspected target navigated or closed",
    ] {
        let left = CdpError::Chrome(chromey::types::Error {
            code: -32000,
            message: message.into(),
        });
        assert!(matches!(Error::from(left), Error::Moved(m) if m == message));
    }
}

#[test]
fn a_lost_connection_is_transport() {
    assert!(Error::from(CdpError::NoResponse).is_transport());
    assert!(Error::from(CdpError::Io(std::io::Error::other("reset"))).is_transport());
    assert!(!Error::from(CdpError::Timeout).is_transport());
    assert!(matches!(
        Error::from(CdpError::msg("net::ERR_NAME_NOT_RESOLVED")),
        Error::Message(m) if m == "net::ERR_NAME_NOT_RESOLVED"
    ));
}

#[test]
fn an_error_is_written_with_its_sources_after_a_colon() {
    let launch = Error::launch(
        "start /bin/browser",
        Some(std::io::Error::other("no such file")),
    );
    assert_eq!(
        chain(&launch).to_string(),
        "start /bin/browser: no such file"
    );
    assert_eq!(chain(&Error::PageGone).to_string(), "the page went away");
}
