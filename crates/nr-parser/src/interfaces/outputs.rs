use std::collections::HashMap;

use bytes::Bytes;
use nr_shared::model::Format;
use nr_shared::producer::FileSink;

use super::ParseError;

/// Write side of one output format.
#[derive(Debug, Clone)]
pub struct OutputSink(pub FileSink);

impl OutputSink {
    /// Send `chunk` on to storage, waiting while the store is slow.
    ///
    /// # Errors
    /// [`ParseError::OutputClosed`] when the receiving side went away.
    pub async fn write(&self, chunk: impl Into<Bytes>) -> Result<(), ParseError> {
        self.0
            .write(chunk)
            .await
            .map_err(|_| ParseError::OutputClosed)
    }

    /// `write` for converters running on a blocking thread.
    ///
    /// # Errors
    /// [`ParseError::OutputClosed`] when the receiving side went away.
    pub fn blocking_write(&self, chunk: impl Into<Bytes>) -> Result<(), ParseError> {
        self.0
            .blocking_write(chunk)
            .map_err(|_| ParseError::OutputClosed)
    }
}

/// The sinks of every format this parser makes for one document.
#[derive(Debug, Clone, Default)]
pub struct Outputs {
    sinks: HashMap<Format, OutputSink>,
}

impl Outputs {
    pub(crate) fn insert(&mut self, format: Format, sink: OutputSink) {
        self.sinks.insert(format, sink);
    }

    /// The sink for `format`, if this parser makes it for the task.
    pub fn get(&self, format: &Format) -> Option<OutputSink> {
        self.sinks.get(format).cloned()
    }

    pub(crate) async fn finish(&self) {
        for sink in self.sinks.values() {
            sink.0.finish().await;
        }
    }
}
