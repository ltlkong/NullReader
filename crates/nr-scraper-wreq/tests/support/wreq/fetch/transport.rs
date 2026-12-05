impl Transports {
    /// Every profile with the fingerprint it is listed with.
    pub(super) fn entries(&self) -> impl Iterator<Item = (Profile, &Tls, &Wire)> {
        self.0.iter().map(|(p, e)| (*p, &e.tls, &e.http2))
    }
}
