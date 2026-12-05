use super::*;

/// What a head keeps of `digest`.
pub(super) fn kept(digest: &str) -> Kept {
    Kept {
        // Numbers past what a double holds exactly are kept as written.
        policy: serde_json::json!({"v": 1, "t": 1_796_040_000_123_456_789_u64, "h": {"a/b": "\"q\""}}),
        every_visitor_alike: true,
        digest: digest.to_string(),
        body: format!("r/20261201/{digest}"),
    }
}
