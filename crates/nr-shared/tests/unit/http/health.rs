use super::*;

#[tokio::test]
async fn the_route_answers_ok() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router::<()>()).await.unwrap() });
    let answer = reqwest::get(format!("http://{addr}{}", paths::HEALTH))
        .await
        .unwrap();
    assert_eq!(answer.status(), reqwest::StatusCode::OK);
    assert_eq!(answer.text().await.unwrap(), "ok");
}
