use super::*;

impl Snapshot {
    /// The registered kinds of `class`, by name.
    pub fn kinds_of(&self, class: EngineClass) -> Vec<&ScraperKind> {
        self.scrapers
            .iter()
            .filter(|(_, d)| d.class() == Some(class))
            .map(|(kind, _)| kind)
            .collect()
    }
}
