use super::*;

#[test]
fn multi_value_headers() {
    let h = headers_of(&serde_json::json!({"Set-Cookie": "a=1\nb=2", "Content-Type": "text/html"}));
    assert_eq!(h.get_all("set-cookie").iter().count(), 2);
    assert_eq!(h.get("content-type").unwrap(), "text/html");
}
