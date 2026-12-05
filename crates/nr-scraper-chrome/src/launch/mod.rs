//! How stock Chrome is started: the browser the `chrome` section names, with one extra switch.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use cdp_pilot::Build;
use nr_scraper::interfaces::tool::Source;

/// The extra switch for stock Chrome.
const STOCK_CHROME: &[&str] = &["--disable-blink-features=AutomationControlled"];

/// Stock Chrome, with its extra switch.
pub(crate) fn stock_chrome() -> Build {
    Build::with_switches(
        STOCK_CHROME
            .iter()
            .map(std::string::ToString::to_string)
            .collect(),
    )
}

/// Bind callbacks to the interface that reaches the renderer. The renderer
/// network can be distinct from the one carrying the API and storage traffic.
pub(crate) async fn callback_bind(source: &Source) -> std::io::Result<IpAddr> {
    let Source::Discover(endpoint) = source else {
        return Ok(Ipv4Addr::LOCALHOST.into());
    };
    let mut last = std::io::Error::other("the debugger address resolved to no IP");
    for remote in tokio::net::lookup_host(endpoint.as_str()).await? {
        let wildcard: IpAddr = if remote.is_ipv4() {
            Ipv4Addr::UNSPECIFIED.into()
        } else {
            Ipv6Addr::UNSPECIFIED.into()
        };
        let route = async {
            let socket = tokio::net::UdpSocket::bind((wildcard, 0)).await?;
            // UDP connect selects the outbound interface without sending a packet.
            socket.connect(remote).await?;
            Ok(socket.local_addr()?.ip())
        };
        match route.await {
            Ok(bind) => return Ok(bind),
            Err(err) => last = err,
        }
    }
    Err(last)
}

#[cfg(test)]
#[path = "../../tests/unit/launch/mod.rs"]
mod tests;
