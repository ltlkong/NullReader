use super::*;

fn sent(id: &str, headers: &[(&str, &str)]) -> Crossing {
    Crossing::Sent {
        id: id.into(),
        headers: headers
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect(),
    }
}

fn chunk(id: &str, encoded: u64) -> Crossing {
    Crossing::Chunk {
        id: id.into(),
        encoded,
    }
}

fn finished(id: &str, encoded: u64) -> Crossing {
    Crossing::Finished {
        id: id.into(),
        encoded,
    }
}

/// What `events`, told in order, come to.
fn counted(counting: &mut Counting, events: Vec<Crossing>) -> u64 {
    events.into_iter().map(|e| counting.crossed(e)).sum()
}

const GET: [(&str, &str); 3] = [(":method", "GET"), (":path", "/app.js"), ("accept", "*/*")];

/// `name: value\r\n` of each.
fn lines(headers: &[(&str, &str)]) -> u64 {
    headers
        .iter()
        .map(|(n, v)| (n.len() + 2 + v.len() + 2) as u64)
        .sum()
}

#[test]
fn a_request_counts_its_head_as_sent_and_its_response_as_received() {
    // Recorded as a page's script came.
    let mut counting = Counting::default();
    let events = vec![
        sent("1.1", &GET),
        chunk("1.1", 1_000),
        chunk("1.1", 500),
        finished("1.1", 1_700),
    ];
    assert_eq!(counted(&mut counting, events), lines(&GET) + 1_700);
    // A response told whole at its end alone.
    assert_eq!(counted(&mut counting, vec![finished("1.2", 300)]), 300);
}

#[test]
fn a_request_body_counts_by_its_length() {
    let post = [(":method", "POST"), ("content-length", "50")];
    let mut counting = Counting::default();
    assert_eq!(counting.crossed(sent("2.1", &post)), lines(&post) + 50);
}

#[test]
fn a_request_given_in_the_browser_counts_nothing() {
    let mut counting = Counting::default();
    counting.served("3.1");
    let events = vec![chunk("3.1", 4_000), finished("3.1", 4_200)];
    assert_eq!(counted(&mut counting, events), 0);
    // Forgotten once it ended: the id names nothing given any more.
    assert_eq!(counting.crossed(chunk("3.1", 10)), 10);
}

#[test]
fn a_response_that_failed_keeps_what_was_told_of_it() {
    let mut counting = Counting::default();
    let events = vec![
        sent("4.1", &GET),
        chunk("4.1", 800),
        Crossing::Failed { id: "4.1".into() },
    ];
    assert_eq!(counted(&mut counting, events), lines(&GET) + 800);
    // A request blocked before it was sent is told only as failed.
    assert_eq!(counting.crossed(Crossing::Failed { id: "4.2".into() }), 0);
}

#[test]
fn a_websocket_frame_counts_its_payload() {
    let mut counting = Counting::default();
    assert_eq!(counting.crossed(Crossing::Frame { bytes: 42 }), 42);
}
