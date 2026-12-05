use super::*;
use crate::interfaces::bundle::Tls;
use crate::net::capture::{Preface, Request};

fn captured(stream: u32, headers: &[(&str, &str)]) -> Captured {
    Captured {
        hello: Tls {
            ja4_r: format!("t13d_{stream}"),
            groups: vec![29],
        },
        preface: Preface {
            settings: vec![(1, 65536)],
            window_update: Some(15_663_105),
            frames: vec![4, 8, 1],
        },
        request: Request {
            stream,
            priority: None,
            headers: headers
                .iter()
                .map(|(n, v)| (n.to_string(), v.to_string()))
                .collect(),
        },
    }
}

#[test]
fn the_second_navigations_headers_with_the_cookies_place_and_the_first_connection() {
    let fresh = captured(1, &[(":method", "GET"), ("user-agent", "UA")]);
    let navigation = captured(
        3,
        &[
            (":method", "GET"),
            (":path", "/t/b"),
            ("user-agent", "UA"),
            ("cookie", COOKIE),
            ("priority", "u=0, i"),
        ],
    );
    let (headers, transport) = measured(&fresh, &navigation).unwrap();
    assert_eq!(
        headers,
        vec![
            ("user-agent".to_string(), "UA".to_string()),
            ("cookie".into(), String::new()),
            ("priority".into(), "u=0, i".into()),
        ]
    );
    assert_eq!(transport.tls.ja4_r, "t13d_1");
    assert_eq!(transport.http2.window_update, 15_663_105);
    assert_eq!(transport.http2.pseudo_header_order, "m");
}

#[test]
fn a_navigation_without_the_cookie_is_no_measurement() {
    let fresh = captured(1, &[(":method", "GET")]);
    let navigation = captured(3, &[(":method", "GET"), ("user-agent", "UA")]);
    assert!(measured(&fresh, &navigation).is_err());
}
