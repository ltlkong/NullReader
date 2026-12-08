use serde::{Deserialize, Serialize};

use super::Country;

/// Id of the built-in seed that stands for "no proxy, this machine's own IP".
pub const LOCAL_SEED_ID: &str = "local";

/// Placeholder in a rotating seed's URL that is replaced by a session token.
pub const SESSION_PLACEHOLDER: &str = "{session}";

/// How a proxy seed yields exit IPs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, strum::IntoStaticStr)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ProxyKind {
    /// Direct connection from the scraper's own address.
    Local,
    /// A fixed exit (static ISP / datacenter proxy): one URL, one IP.
    Isp,
    /// A rotating gateway: the provider maps a session token in the credentials to an exit IP and
    /// keeps it for `sticky_ms`. On a site it goes out through the site's tokens ([`SiteToken`]),
    /// one while the site is calm, one more each time all are at a limit, so the site sees the
    /// same few addresses from it while they live.
    Rotating,
}

impl ProxyKind {
    /// The name as written (`isp`).
    pub fn as_str(self) -> &'static str {
        self.into()
    }

    /// What it costs to go out through a seed of the kind: local, then isp, then rotating.
    pub fn cost(self) -> u8 {
        match self {
            ProxyKind::Local => 0,
            ProxyKind::Isp => 1,
            ProxyKind::Rotating => 2,
        }
    }

    /// The kind of a name as written; none for a name it is not.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "local" => ProxyKind::Local,
            "isp" => ProxyKind::Isp,
            "rotating" => ProxyKind::Rotating,
            _ => return None,
        })
    }
}

/// Whether `id` can name a seed: 1-128 of letters, digits, `-`, `_`, `.`, not only dots.
pub fn is_valid_seed_id(id: &str) -> bool {
    is_valid_group(id) && !id.bytes().all(|b| b == b'.')
}

/// Whether `name` can name a seed group: 1-128 of letters, digits, `-`, `_`, `.`.
pub fn is_valid_group(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// A proxy definition from which concrete connections are derived.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct ProxySeed {
    /// Name of the seed (see [`is_valid_seed_id`]).
    pub id: String,
    /// How the seed yields its exits.
    pub kind: ProxyKind,
    /// Proxy URL; `None` for `Local`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Exit market (ISO country code) as the operator set it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub market: Option<Country>,
    /// How long a rotating session keeps its exit IP (ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sticky_ms: Option<u64>,
    /// Seeds from one provider that sites tend to judge together (1-128 of letters, digits, `-`,
    /// `_`, `.`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

impl ProxySeed {
    /// The built-in direct seed.
    pub fn local() -> Self {
        Self {
            id: LOCAL_SEED_ID.to_string(),
            kind: ProxyKind::Local,
            url: None,
            market: None,
            sticky_ms: None,
            group: None,
        }
    }

    /// The group the seed is counted and left out with ([`GroupKey::of`]).
    pub fn group_key(&self) -> GroupKey {
        GroupKey::of(&self.id, self.group.as_deref())
    }

    /// Check the definition is usable for its kind.
    ///
    /// # Errors
    /// A message saying what is wrong.
    pub fn validate(&self) -> Result<(), String> {
        if !is_valid_seed_id(&self.id) {
            return Err("id must be 1-128 of letters, digits, '-', '_', '.', not only dots".into());
        }
        if self.group.as_deref().is_some_and(|g| !is_valid_group(g)) {
            return Err("group must be 1-128 of letters, digits, '-', '_', '.'".into());
        }
        match (self.kind, self.url.as_deref()) {
            (ProxyKind::Local, None) => return Ok(()),
            (ProxyKind::Local, Some(_)) => return Err("a local seed has no url".into()),
            (_, None) => return Err("url is required".into()),
            (ProxyKind::Rotating, Some(url)) if !url.contains(SESSION_PLACEHOLDER) => {
                return Err(format!(
                    "a rotating seed's url must contain {SESSION_PLACEHOLDER}"
                ));
            }
            (ProxyKind::Isp, Some(url)) if url.contains(SESSION_PLACEHOLDER) => {
                return Err(format!(
                    "an isp seed's url must not contain {SESSION_PLACEHOLDER}"
                ));
            }
            _ => {}
        }
        if self.kind == ProxyKind::Rotating && self.sticky_ms.is_none_or(|ms| ms < 1000) {
            return Err(
                "a rotating seed needs sticky_ms, a second (1000) or more: how long a \
                 session keeps its exit"
                    .into(),
            );
        }
        // As a connection is made through it: a rotating seed's with a session token in its place.
        match self.url_for("check") {
            Some(url) if reqwest::Proxy::all(&url).is_err() => {
                Err("url is not a valid proxy url".into())
            }
            _ => Ok(()),
        }
    }

    /// How long an exit through it lasts from its token's giving: a rotating seed's sticky window;
    /// none for a seed whose exit does not end.
    pub fn window_ms(&self) -> Option<u64> {
        self.sticky_ms.filter(|_| self.kind == ProxyKind::Rotating)
    }

    /// The address a connection through the seed goes to.
    pub fn url_for(&self, token: &str) -> Option<String> {
        self.url
            .as_ref()
            .map(|url| url.replace(SESSION_PLACEHOLDER, token))
    }
}

/// A seed group as the marks, the usage counters and the learned rows name it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GroupKey(String);

impl GroupKey {
    /// The group of seed `seed_id`, of `group` when the operator named one.
    pub fn of(seed_id: &str, group: Option<&str>) -> Self {
        Self(match group {
            Some(group) => format!("g:{group}"),
            None => format!("s:{seed_id}"),
        })
    }

    /// A key as written ([`GroupKey::as_str`]), read back.
    pub fn from_written(key: String) -> Self {
        Self(key)
    }

    /// Whether the operator named the group.
    pub fn named(&self) -> bool {
        self.0.starts_with("g:")
    }

    /// The key as written.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for GroupKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where a seed's exit comes out, as its last health check measured it through the seed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ExitPlace {
    /// ISO country code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<Country>,
    /// IANA time zone (`America/Vancouver`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    /// Its position.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<GeoPoint>,
}

/// A position in degrees (WGS 84).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct GeoPoint {
    /// Degrees north of the equator (negative: south).
    pub latitude: f64,
    /// Degrees east of Greenwich (negative: west).
    pub longitude: f64,
}

/// A rotating seed's token on a site (routes.md, **A site's token on a rotating seed**): what the
/// provider reads in the proxy's user name to keep one exit address, and when it was given. Its
/// window, the seed's `sticky_ms`, runs from then. A site has one or more of each rotating seed,
/// given and dropped by the proxy pool's store alone (`ProxyStore::take_token`,
/// `ProxyStore::drop_token`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteToken {
    /// The token: unique and alphanumeric.
    pub token: String,
    /// When it was given (unix ms).
    pub given_at_ms: u64,
}

/// The proxy a step must use, as given to a scraper. Kept with what it served (a session, a warm
/// page, a kind's recent success on a site), it is that exit until it ends
/// ([`ProxyRef::expires_at_ms`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProxyRef {
    /// Seed id; this is what usage and success statistics are keyed by.
    pub id: String,
    /// How the seed yields its exits.
    pub kind: ProxyKind,
    /// Proxy URL to connect through (a rotating seed's carries its site token); `None` means
    /// connect directly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The seed's market as the operator set it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub market: Option<Country>,
    /// How long a rotating seed's token keeps its exit (ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sticky_ms: Option<u64>,
    /// Where the seed's last check came out (a browser shows it as its visitor's place).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<ExitPlace>,
    /// The seed's group, as the operator set it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The IP address the seed's last health check exited from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_ip: Option<String>,
    /// A rotating seed's site token, which its url carries, with when it was given; none through
    /// any other seed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<SiteToken>,
}

impl ProxyRef {
    /// The country it comes out in, as the seed's check measured it.
    pub fn country(&self) -> Option<Country> {
        self.place.as_ref()?.country
    }

    /// The group it is counted and left out with ([`GroupKey::of`]).
    pub fn group_key(&self) -> GroupKey {
        GroupKey::of(&self.id, self.group.as_deref())
    }

    /// When the exit stops existing: through a site token, at the end of the token's window, which
    /// runs from its giving, not from any use's start (routes.md); none through any other.
    pub fn expires_at_ms(&self) -> Option<u64> {
        self.token.as_ref().map(|token| {
            let sticky = self.sticky_ms.unwrap_or(0);
            token.given_at_ms.saturating_add(sticky)
        })
    }

    /// Valkey expiry for the exit kept (ms), capped by `max_ms`.
    pub fn ttl_ms(&self, now_ms: u64, max_ms: u64) -> u64 {
        match self.expires_at_ms() {
            Some(at) => at.saturating_sub(now_ms).clamp(1, max_ms.max(1)),
            None => max_ms.max(1),
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/model/proxy.rs"]
mod tests;
