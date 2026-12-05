impl Forwarders {
    /// Forwarders running now.
    fn running(&self) -> usize {
        self.running.lock().expect("running lock").len()
    }
}
