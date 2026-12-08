//! The accept loop on a loopback listener.

use std::net::Ipv4Addr;

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;

#[test]
fn only_a_connection_its_client_gave_up_leaves_the_listener_standing() {
    for kind in [
        ErrorKind::ConnectionAborted,
        ErrorKind::ConnectionReset,
        ErrorKind::ConnectionRefused,
        ErrorKind::Interrupted,
    ] {
        assert!(given_up(kind), "{kind:?}");
    }
    // Out of descriptors, of memory: the listener's own.
    for kind in [
        ErrorKind::Other,
        ErrorKind::OutOfMemory,
        ErrorKind::PermissionDenied,
    ] {
        assert!(!given_up(kind), "{kind:?}");
    }
}

#[tokio::test]
async fn each_connection_is_served_by_a_task_of_its_own() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let served = tokio::spawn(serve(
        listener,
        "test",
        None,
        |mut stream: TcpStream| async move {
            let mut byte = [0];
            if stream.read_exact(&mut byte).await.is_ok() {
                let _ = stream.write_all(&byte).await;
            }
        },
    ));
    // Two at once: the first, held open, does not keep the second waiting.
    let mut first = TcpStream::connect(addr).await.unwrap();
    let mut second = TcpStream::connect(addr).await.unwrap();
    second.write_all(b"b").await.unwrap();
    let mut echoed = [0];
    second.read_exact(&mut echoed).await.unwrap();
    assert_eq!(&echoed, b"b");
    first.write_all(b"a").await.unwrap();
    first.read_exact(&mut echoed).await.unwrap();
    assert_eq!(&echoed, b"a");
    served.abort();
}
