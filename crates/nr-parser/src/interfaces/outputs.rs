use std::collections::HashMap;

use bytes::Bytes;
use nr_shared::model::Format;
use nr_shared::producer::FileSink;

use super::ParseError;

/// Write side of one output format.
#[derive(Debug, Clone)]
pub(crate) struct OutputSink(pub(crate) FileSink);

impl OutputSink {
    /// Send `chunk` on to storage, waiting while the store is slow.
    ///
    /// # Errors
    /// [`ParseError::OutputClosed`] when the receiving side went away.
    pub(crate) async fn write(&self, chunk: impl Into<Bytes>) -> Result<(), ParseError> {
        self.0
            .write(chunk)
            .await
            .map_err(|_| ParseError::OutputClosed)
    }
}

/// The sinks of every format this parser makes for one document.
#[derive(Debug, Clone, Default)]
pub(crate) struct Outputs {
    sinks: HashMap<Format, OutputSink>,
}

impl Outputs {
    pub(crate) fn insert(&mut self, format: Format, sink: OutputSink) {
        self.sinks.insert(format, sink);
    }

    /// The sinks of `formats`, each where this parser makes it for the task; the others are let go,
    /// so that each output stays open only through the handle that writes it.
    pub(crate) fn take<const N: usize>(mut self, formats: [&Format; N]) -> [Option<OutputSink>; N] {
        formats.map(|format| self.sinks.remove(format))
    }

    pub(crate) async fn finish(&self) {
        for sink in self.sinks.values() {
            sink.0.finish().await;
        }
    }
}
