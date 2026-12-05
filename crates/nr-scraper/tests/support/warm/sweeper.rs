/// In tests: let a sweeper woken at the same instant as the test run first.
pub(crate) async fn let_it_run() {
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
}
