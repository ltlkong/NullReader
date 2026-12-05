//! Credential masking.

const MASK: &str = "***";

/// Replace the userinfo of every `scheme://userinfo@host` occurrence in `text` with `***`.
pub fn mask_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find("://") {
        let authority_start = pos + 3;
        out.push_str(&rest[..authority_start]);
        let after = &rest[authority_start..];
        // The authority ends at the path/query/fragment or anything that cannot appear in a URL
        // written inside prose or JSON.
        let end = after
            .find(|c: char| {
                matches!(c, '/' | '?' | '#')
                    || c.is_whitespace()
                    || matches!(c, '"' | '\'' | '<' | '>' | ')' | ',')
            })
            .unwrap_or(after.len());
        let authority = &after[..end];
        match authority.rfind('@') {
            Some(at) => {
                out.push_str(MASK);
                out.push_str(&authority[at..]);
            }
            None => out.push_str(authority),
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

/// A proxy URL may also be written without a scheme (`user:pw@host:port`).
pub fn mask_url(url: &str) -> String {
    if url.contains("://") {
        return mask_text(url);
    }
    let end = url.find(['/', '?', '#']).unwrap_or(url.len());
    match url[..end].rfind('@') {
        Some(at) => format!("{MASK}{}", &url[at..]),
        None => url.to_string(),
    }
}

/// `text` without the address of the proxy at `proxy_url`: its `host:port` becomes `[proxy]`.
pub fn without_proxy_address(text: &str, proxy_url: &str) -> String {
    let authority = proxy_url
        .split_once("://")
        .map_or(proxy_url, |(_, rest)| rest);
    let authority = &authority[..authority.find(['/', '?', '#']).unwrap_or(authority.len())];
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = match host_port.rsplit_once(':') {
        Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => host_port,
    };
    if host.is_empty() {
        return text.to_string();
    }
    replace_whole(&replace_whole(text, host_port), host)
}

/// `text` with each occurrence of `name` that is a whole name replaced by `[proxy]`.
fn replace_whole(text: &str, name: &str) -> String {
    let part = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(name) {
        let before = rest[..at].chars().next_back().or(out.chars().next_back());
        let after = rest[at + name.len()..].chars().next();
        out.push_str(&rest[..at]);
        // A trailing dot ends a sentence, not a name.
        let after_is_part = after.is_some_and(|c| part(c) && c != '.')
            || (after == Some('.')
                && rest[at + name.len() + 1..]
                    .chars()
                    .next()
                    .is_some_and(char::is_alphanumeric));
        if before.is_some_and(part) || after_is_part {
            out.push_str(name);
        } else {
            out.push_str(PROXY);
        }
        rest = &rest[at + name.len()..];
    }
    out.push_str(rest);
    out
}

const PROXY: &str = "[proxy]";

#[cfg(test)]
#[path = "../../tests/unit/mask/mod.rs"]
mod tests;
