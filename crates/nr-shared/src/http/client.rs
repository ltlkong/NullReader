//! The HTTP clients a service builds: the one of the calls between services, and the builder of
//! one of the outside services a worker calls.

/// The client of the calls between services, tuned for many small concurrent calls: one per
/// process, shared by all its calls. A service's answer is taken as it comes: a redirect is not
/// followed (the gateway forwards it as answered; no internal API answers one).
///
/// # Errors
/// When the client cannot be built (its TLS backend cannot start).
pub fn internal_client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .pool_idle_timeout(std::time::Duration::from_secs(600))
        .tcp_nodelay(true)
        .connect_timeout(std::time::Duration::from_secs(3))
        .no_proxy()
        .build()
}

/// The builder of a client of the outside services a worker calls (a proxy check, a filter list's
/// host): no proxy the environment names, each call bounded by `timeout`. A caller going out
/// through a seed adds its proxy.
pub fn outside(timeout: std::time::Duration) -> reqwest::ClientBuilder {
    reqwest::Client::builder().no_proxy().timeout(timeout)
}
