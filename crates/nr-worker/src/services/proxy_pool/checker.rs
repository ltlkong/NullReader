use std::time::Duration;

use nr_shared::error::chain;
use nr_shared::model::{Country, ExitPlace, GeoPoint, ProxySeed};
use nr_shared::proxy_pool::Probe;
use serde::Deserialize;
use tokio::time::Instant;

/// How long the check's small reply may take.
const TIMEOUT: Duration = Duration::from_secs(10);

/// How long the check's download may take (2026-12-08: bounded by a deadline): past it, the
/// exit's speed is not measured. Measured through the development stack's seeds on 2026-12-08,
/// a download took 0.1 to 10 s.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30);

/// The bytes the speed check's address answers (`worker.proxy_speed_url`): the fixed body whose
/// download time is the exit's speed (2026-12-08: 256 KB).
const SPEED_BYTES: u64 = 262_144;

/// What the check service says of the caller, as ipinfo.io's `/json` answers.
#[derive(Deserialize)]
struct WhoAmI {
    ip: Option<String>,
    country: Option<String>,
    timezone: Option<String>,
    loc: Option<String>,
}

/// What a check read of the service's answer.
#[derive(Debug, Clone, PartialEq)]
struct Reading {
    pub exit_ip: Option<String>,
    pub place: Option<ExitPlace>,
    /// What the answer did not say, or said in a way that does not read.
    pub missing: Vec<String>,
}

impl WhoAmI {
    fn reading(self) -> Reading {
        let mut missing = Vec::new();
        let text = |value: Option<String>, what: &str, missing: &mut Vec<String>| {
            let value = value
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty());
            if value.is_none() {
                missing.push(format!("no {what}"));
            }
            value
        };
        let exit_ip = text(self.ip, "ip", &mut missing);
        let country = match text(self.country, "country", &mut missing) {
            Some(raw) => match Country::parse(&raw) {
                Ok(country) => Some(country),
                Err(why) => {
                    missing.push(format!("a country that does not read ({why})"));
                    None
                }
            },
            None => None,
        };
        let timezone = text(self.timezone, "time zone", &mut missing);
        let location = match text(self.loc, "position", &mut missing) {
            Some(loc) => match location(&loc) {
                Ok(point) => Some(point),
                Err(why) => {
                    missing.push(format!("a position that does not read ({loc:?}: {why})"));
                    None
                }
            },
            None => None,
        };
        let place =
            (country.is_some() || timezone.is_some() || location.is_some()).then_some(ExitPlace {
                country,
                timezone,
                location,
            });
        Reading {
            exit_ip,
            place,
            missing,
        }
    }
}

/// `"lat,lon"` in degrees, both in range.
fn location(loc: &str) -> Result<GeoPoint, &'static str> {
    let (lat, lon) = loc.split_once(',').ok_or("not \"lat,lon\"")?;
    let latitude: f64 = lat
        .trim()
        .parse()
        .map_err(|_| "a latitude that is no number")?;
    let longitude: f64 = lon
        .trim()
        .parse()
        .map_err(|_| "a longitude that is no number")?;
    if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
        return Err("out of range");
    }
    Ok(GeoPoint {
        latitude,
        longitude,
    })
}

/// What a check reads of the service's answer.
fn reading(body: &[u8]) -> Result<Reading, String> {
    serde_json::from_slice::<WhoAmI>(body)
        .map(WhoAmI::reading)
        .map_err(|err| format!("the check service's answer does not read: {err}"))
}

/// Fetch the check URL the way a scrape through this seed would, then download the speed URL's
/// fixed body through the same exit ([`download`]), a rotating seed's session named by `token` (a
/// new id). A download that failed fails the speed check alone: the seed's health is the small
/// reply's.
pub(super) async fn probe(
    seed: &ProxySeed,
    check_url: &str,
    speed_url: &str,
    token: uuid::Uuid,
) -> Result<Probe, String> {
    let session = token.simple().to_string();
    let mut builder = nr_shared::http::outside(TIMEOUT);
    if let Some(url) = seed.url_for(&session[..12]) {
        let proxy = reqwest::Proxy::all(url)
            .map_err(|err| format!("the seed's url is not a proxy url: {err}"))?;
        builder = builder.proxy(proxy);
    }
    let client = builder
        .build()
        .map_err(|err| format!("the check's client was not built: {err}"))?;
    let started = Instant::now();
    let resp = client
        .get(check_url)
        .send()
        .await
        .map_err(|err| format!("no answer: {}", chain(&err)))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("the check service answered {status}"));
    }
    let body = resp
        .bytes()
        .await
        .map_err(|err| format!("the answer was not read: {}", chain(&err)))?;
    let latency_ms = started.elapsed().as_millis() as u64;
    let reading = reading(&body)?;
    if !reading.missing.is_empty() {
        tracing::warn!(
            seed_id = %seed.id,
            missing = %reading.missing.join(", "),
            "the proxy check's answer did not say all of the exit: what it did not say is not known of it"
        );
    }
    let download = download(&client, speed_url).await;
    if let Err(why) = &download {
        tracing::warn!(
            seed_id = %seed.id,
            %why,
            "the proxy check's download failed: the exit's speed is not measured"
        );
    }
    Ok(Probe {
        latency_ms,
        exit_ip: reading.exit_ip,
        place: reading.place,
        download,
    })
}

/// How long (ms) the download of `speed_url`'s fixed body ([`SPEED_BYTES`]) took through
/// `client`'s exit, from the request to its last byte; or why it failed: no answer, an answer
/// that is no success, a body of another length, or past [`DOWNLOAD_TIMEOUT`].
async fn download(client: &reqwest::Client, speed_url: &str) -> Result<u64, String> {
    let failed = |what: &str, err: reqwest::Error| {
        if err.is_timeout() {
            format!(
                "the download took longer than {} ms",
                DOWNLOAD_TIMEOUT.as_millis()
            )
        } else {
            format!("{what}: {}", chain(&err))
        }
    };
    let started = Instant::now();
    let mut resp = client
        .get(speed_url)
        .timeout(DOWNLOAD_TIMEOUT)
        .send()
        .await
        .map_err(|err| failed("the download had no answer", err))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("the speed service answered {status}"));
    }
    let mut got: u64 = 0;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|err| failed("the download was not read", err))?
    {
        got += chunk.len() as u64;
        if got > SPEED_BYTES {
            return Err(format!("the download is longer than {SPEED_BYTES} bytes"));
        }
    }
    if got != SPEED_BYTES {
        return Err(format!("the download is {got} bytes, not {SPEED_BYTES}"));
    }
    Ok(started.elapsed().as_millis() as u64)
}

#[cfg(test)]
#[path = "../../../tests/unit/services/proxy_pool/checker.rs"]
mod tests;
