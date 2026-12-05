#![expect(
    clippy::disallowed_methods,
    reason = "tests run on simulated time: a sleep moves the paused clock"
)]

use std::time::Duration;

use super::super::MemoryBodies;
use super::*;

const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

#[test]
fn a_digest_is_the_sha_256_in_lower_case_hex() {
    assert_eq!(digest(b"abc"), ABC);
}

#[tokio::test]
async fn a_body_is_read_as_the_bytes_its_digest_names() {
    let storage = MemoryBodies::default();
    storage
        .put("r/20261201/x", Bytes::from_static(b"abc"))
        .await
        .unwrap();
    assert_eq!(
        read(&storage, "r/20261201/x", ABC).await,
        Some(Bytes::from_static(b"abc"))
    );
}

#[tokio::test]
async fn other_bytes_or_none_are_not_read() {
    let storage = MemoryBodies::default();
    storage
        .put("r/20261201/x", Bytes::from_static(b"abd"))
        .await
        .unwrap();
    assert_eq!(read(&storage, "r/20261201/x", ABC).await, None);
    assert_eq!(read(&storage, "r/20261201/y", ABC).await, None);
}

/// A storage that answers only after `after`.
struct Slow {
    after: Duration,
}

#[async_trait]
impl BodyStorage for Slow {
    async fn put(&self, _: &str, _: Bytes) -> Result<(), String> {
        Ok(())
    }

    async fn get(&self, _: &str) -> Result<Option<Bytes>, String> {
        tokio::time::sleep(self.after).await;
        Ok(Some(Bytes::from_static(b"abc")))
    }
}

#[tokio::test(start_paused = true)]
async fn a_body_is_read_within_its_time_or_not_at_all() {
    let in_time = Slow {
        after: READ_TIME - Duration::from_millis(1),
    };
    assert!(read(&in_time, "k", ABC).await.is_some());
    let late = Slow {
        after: READ_TIME + Duration::from_millis(1),
    };
    assert_eq!(read(&late, "k", ABC).await, None);
}
