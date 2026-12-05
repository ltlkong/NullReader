use super::*;

impl<K, V> Held<K, V>
where
    K: Weigh + Hash + Eq + Clone + Send + Sync + 'static,
    V: Weigh + Clone + Send + Sync + 'static,
{
    /// Whether the changes are being heard: what is held is kept fresh.
    pub fn is_kept(&self) -> bool {
        self.kept.load(Ordering::Acquire)
    }
}
