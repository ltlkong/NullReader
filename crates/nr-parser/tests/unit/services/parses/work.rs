//! A parse reads its document from the worker by the storage key it names, makes the formats it
//! names, stores them through the standard output path, and tells its conversion to stop once
//! nothing waits for it.

use std::sync::Arc;

use nr_testing::formats::{DOC, TEXT_A, TEXT_B};

use super::*;
use crate::Parser;
use crate::services::parses::sample::{
    CHARSET, Echo, Floods, GoesOn, NOW, PAGE, context, parse, pipeline, spec,
};
use nr_shared::model::{ContentKind, Format};

/// A task asking for `formats`, its document stored, and the pipeline of `parser` over the worker
/// that holds it.
async fn stored(
    parser: Arc<dyn Parser>,
    formats: Vec<Format>,
) -> (
    Pipeline,
    TaskContext,
    crate::services::parses::worker::Blobs,
    uuid::Uuid,
) {
    let task = Clock::simulated(NOW).new_id();
    let context = context(&spec(task, formats));
    let (pipeline, blobs) = pipeline(parser).await;
    blobs.place(&crate::services::parses::sample::document_key(task), PAGE);
    (pipeline, context, blobs, task)
}

#[tokio::test]
async fn makes_the_formats_its_parse_names_of_the_document_read_by_its_key() {
    let (pipeline, context, blobs, task) = stored(
        Arc::new(Echo),
        vec![DOC.format, TEXT_B.format, TEXT_A.format],
    )
    .await;
    let artifacts = pipeline
        .run(
            &parse(task, vec![TEXT_B.format, TEXT_A.format]),
            &context,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let made: Vec<Format> = artifacts.iter().map(|a| a.format.clone()).collect();
    assert_eq!(made, vec![TEXT_B.format, TEXT_A.format]);
    // Named by the formats and the extensions the parser declared, read by the charset the parse
    // names.
    let echo = |format: &str| format!("{format}:{CHARSET}:<p>x</p>").into_bytes();
    assert_eq!(blobs.ending("/3/text-b.json").unwrap(), echo("text-b"));
    assert_eq!(blobs.ending("/3/text-a.txt").unwrap(), echo("text-a"));
    assert_eq!(artifacts[1].content_type, "text/plain; charset=utf-8");
    assert_eq!(blobs.stored().len(), 2, "the document is not stored again");
}

#[tokio::test]
async fn a_parse_that_does_not_fit_the_parser_is_refused() {
    let (pipeline, context, blobs, task) = stored(Arc::new(Echo), vec![TEXT_A.format]).await;
    let mut picture = parse(task, vec![TEXT_A.format]);
    picture.content = ContentKind::from_static("picture-a");
    let err = pipeline
        .run(&picture, &context, CancellationToken::new())
        .await
        .unwrap_err();
    assert!(
        matches!(&err, PipelineError::Unfit(m) if m.contains("accepts page-a, not picture-a")),
        "{err}"
    );
    let err = pipeline
        .run(
            &parse(task, vec![Format::from_static("table-a")]),
            &context,
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(&err, PipelineError::Unfit(m) if m.contains("parser `echo` does not make table-a")),
        "{err}"
    );
    let failure = err.failure("echo");
    assert_eq!(failure.reason, FailureReason::Internal);
    assert!(blobs.stored().is_empty());
}

#[tokio::test]
async fn a_document_the_worker_does_not_hold_fails_the_parse() {
    let task = Clock::simulated(NOW).new_id();
    let context = context(&spec(task, vec![TEXT_A.format]));
    let (pipeline, blobs) = pipeline(Arc::new(Echo)).await;
    let err = pipeline
        .run(
            &parse(task, vec![TEXT_A.format]),
            &context,
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, PipelineError::Document(_)), "{err}");
    let failure = err.failure("echo");
    assert_eq!(failure.reason, FailureReason::Storage);
    assert!(
        failure.message.starts_with("the document was not read"),
        "{failure:?}"
    );
    assert!(blobs.stored().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_parse_past_its_deadline_fails_waiting_on_its_parser() {
    let (parser, started, told) = GoesOn::new();
    let (pipeline, context, blobs, task) = stored(Arc::new(parser), vec![TEXT_A.format]).await;
    let mut late = parse(task, vec![TEXT_A.format]);
    late.deadline_at_ms = NOW;
    let run = tokio::spawn(async move {
        pipeline
            .run(&late, &context, CancellationToken::new())
            .await
    });
    // A conversion that began runs on a blocking thread.
    if started.await.is_ok() {
        tokio::time::advance(Duration::from_millis(1)).await;
    }
    let err = run.await.unwrap().unwrap_err();
    assert!(matches!(err, PipelineError::Deadline), "{err}");
    let failure = err.failure("echo");
    assert_eq!(failure.reason, FailureReason::Timeout);
    assert_eq!(
        failure.waited_on.as_deref(),
        Some(&WaitedOn::Parser {
            parser: "echo".into()
        })
    );
    assert!(blobs.stored().is_empty());
    // The conversion, if it began, was told to stop; one never begun was dropped with its parser.
    let _ = told.await;
}

#[tokio::test]
async fn a_parse_cancelled_while_its_document_converts_stops_the_conversion() {
    let (parser, started, told) = GoesOn::new();
    let (pipeline, context, blobs, task) = stored(Arc::new(parser), vec![TEXT_A.format]).await;
    let cancel = CancellationToken::new();
    let run = tokio::spawn({
        let cancel = cancel.clone();
        async move {
            pipeline
                .run(&parse(task, vec![TEXT_A.format]), &context, cancel)
                .await
        }
    });
    started.await.unwrap();
    cancel.cancel();
    let err = run.await.unwrap().unwrap_err();
    assert!(matches!(err, PipelineError::Canceled), "{err}");
    assert_eq!(err.failure("echo").reason, FailureReason::Canceled);
    told.await.expect("the conversion told to stop");
    assert!(blobs.stored().is_empty());
}

#[tokio::test]
async fn a_run_dropped_while_its_document_converts_stops_the_conversion() {
    let (parser, started, told) = GoesOn::new();
    let (pipeline, context, blobs, task) = stored(Arc::new(parser), vec![TEXT_A.format]).await;
    let run = tokio::spawn(async move {
        pipeline
            .run(
                &parse(task, vec![TEXT_A.format]),
                &context,
                CancellationToken::new(),
            )
            .await
    });
    started.await.unwrap();
    // Nothing waits for it any more (its service stopping): it is dropped.
    run.abort();
    told.await.expect("the conversion told to stop");
    assert!(blobs.stored().is_empty());
}

/// A parse reads, with its document, the snapshots its task's selectors name, and no other.
#[tokio::test]
async fn reads_the_snapshots_its_tasks_selectors_name_alone() {
    let task = Clock::simulated(NOW).new_id();
    let (pipeline, blobs) = pipeline(Arc::new(Echo)).await;
    let key = |index: usize| format!("a/20231114/{task}/3/snapshots/{index}.html");
    blobs.place(&key(0), b"<p>one</p>");
    let stored = |name: &str, index: usize| nr_shared::model::StoredSnapshot {
        name: name.into(),
        storage_key: key(index),
        size: 10,
    };
    let mut named = parse(task, vec![TEXT_A.format]);
    // The second is not in the worker: read, it would fail the parse.
    named.snapshots = vec![stored("page1", 0), stored("page2", 1)];
    let selectors = serde_json::from_value(serde_json::json!({
        "first": { "css": "p", "capture": "page1" },
        "last": { "css": "p" },
    }))
    .unwrap();
    let asked = crate::interfaces::asks::asked_of("https://a.example/p", None, selectors);
    let read = pipeline.snapshots(&named, &asked).await.unwrap();
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].name, "page1");
    assert_eq!(&read[0].body[..], b"<p>one</p>");
}

/// A parse reads, with its document, the style sheets its page links to only for a format made by
/// reading how the page looks.
#[tokio::test]
async fn reads_the_sheets_only_for_a_format_that_reads_the_looks() {
    let task = Clock::simulated(NOW).new_id();
    let (pipeline, blobs) = pipeline(Arc::new(Echo)).await;
    let key = format!("a/20231114/{task}/3/sheets/0.css");
    blobs.place(&key, b"p { color: red }");
    let mut named = parse(task, vec![TEXT_A.format]);
    named.sheets = vec![
        nr_shared::model::StoredSheet {
            url: "https://a.example/site.css".into(),
            storage_key: key,
            size: 16,
        },
        // Not in the worker: read, it would fail the parse.
        nr_shared::model::StoredSheet {
            url: "https://a.example/gone.css".into(),
            storage_key: format!("a/20231114/{task}/3/sheets/1.css"),
            size: 16,
        },
    ];
    assert!(pipeline.sheets(&named, false).await.unwrap().is_empty());
    assert!(pipeline.sheets(&named, true).await.is_err());
    named.sheets.pop();
    let read = pipeline.sheets(&named, true).await.unwrap();
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].url, "https://a.example/site.css");
    assert_eq!(&read[0].body[..], b"p { color: red }");
}

/// A worker that reads every output as it comes but the one whose storage key ends in `refused`,
/// whose connection it closes as soon as that request's head came.
async fn refusing(refused: &'static str) -> WorkerClient {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut read = [0u8; 4096];
                loop {
                    if socket.readable().await.is_err() {
                        return;
                    }
                    match socket.try_read(&mut read) {
                        Ok(0) => return,
                        Ok(n) if head.len() < 8192 => {
                            head.extend_from_slice(&read[..n]);
                            let line = String::from_utf8_lossy(&head);
                            if line
                                .split_once("\r\n")
                                .is_some_and(|(first, _)| first.contains(refused))
                            {
                                // Dropped: its connection closes under its body.
                                return;
                            }
                        }
                        Ok(_) => {}
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                        Err(_) => return,
                    }
                }
            });
        }
    });
    WorkerClient::new(
        nr_shared::http::internal_client().unwrap(),
        &format!("http://{addr}"),
    )
}

#[tokio::test]
async fn a_store_that_fails_is_reported_not_the_others_it_aborts() {
    let (mut pipeline, context, _blobs, task) =
        stored(Arc::new(Floods), vec![TEXT_A.format, TEXT_B.format]).await;
    // `text-a` is held open, its store waiting; `text-b`'s store fails under the conversion.
    pipeline.output = OutputStore::new(refusing("text-b.json").await);
    let err = pipeline
        .run(
            &parse(task, vec![TEXT_A.format, TEXT_B.format]),
            &context,
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(&err, PipelineError::Storage(why) if !why.contains("aborted")),
        "{err}"
    );
}
