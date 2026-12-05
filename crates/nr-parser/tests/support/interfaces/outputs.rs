//! A parser's output sink in memory, for unit-testing converters without the runtime.

use futures::StreamExt;
use nr_shared::producer::{FileStream, file_channel};

use crate::OutputSink;

pub(crate) struct Collected(FileStream);

impl Collected {
    /// Everything written to the sink, once all its handles are dropped.
    pub(crate) async fn collect(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        while let Some(Ok(chunk)) = self.0.next().await {
            out.extend_from_slice(&chunk);
        }
        out
    }
}

/// An output sink that keeps what is written to it in memory.
pub(crate) fn sink() -> (OutputSink, Collected) {
    let (sink, file) = file_channel(32);
    (OutputSink(sink), Collected(file))
}
