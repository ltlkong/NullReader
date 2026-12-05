//! `Retry-After`: seconds, or an HTTP date, made milliseconds from now.

use chrono::DateTime;

/// How long the response asks to wait, in milliseconds from `now_ms`.
pub(super) fn retry_after_ms(value: &str, now_ms: u64) -> Option<u64> {
    let value = value.trim();
    let ms = if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        value.parse::<u64>().ok()?.checked_mul(1000)?
    } else {
        let at = DateTime::parse_from_rfc2822(value).ok()?.timestamp_millis();
        u64::try_from(at).ok()?.checked_sub(now_ms)?
    };
    (ms > 0).then_some(ms)
}

#[cfg(test)]
#[path = "../../../../tests/unit/judge/judging/judgement/retry_after.rs"]
mod tests;
