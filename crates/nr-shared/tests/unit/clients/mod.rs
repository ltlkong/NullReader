use super::{ClientError, check};

fn failed(body: &str) -> reqwest::Response {
    reqwest::Response::from(
        http::Response::builder()
            .status(500)
            .body(body.to_string())
            .expect("a reply"),
    )
}

#[tokio::test]
async fn a_failure_with_the_services_error_body_is_read_as_it() {
    let body = r#"{"error":{"code":"internal","message":"it broke"}}"#;
    let Err(ClientError::Api {
        status,
        code,
        message,
    }) = check("http://worker", failed(body)).await
    else {
        panic!("a failure");
    };
    assert_eq!(
        (status, code.as_str(), message.as_str()),
        (500, "internal", "it broke")
    );
}

#[tokio::test]
async fn a_failure_that_is_not_ours_keeps_the_start_of_its_text() {
    let Err(ClientError::Api {
        status,
        code,
        message,
    }) = check("http://worker", failed("not found")).await
    else {
        panic!("a failure");
    };
    assert_eq!(
        (status, code.as_str(), message.as_str()),
        (500, "http_500", "HTTP 500: not found")
    );
}
