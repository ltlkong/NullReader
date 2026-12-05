//! A scripted service the gateway forwards to.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use tokio::net::TcpListener;

/// What a scripted service was sent.
#[derive(Debug, Clone)]
pub(crate) struct Heard {
    pub(crate) method: String,
    /// Its path and query, as they came.
    pub(crate) uri: String,
    pub(crate) headers: HeaderMap,
    pub(crate) body: Bytes,
}

/// A scripted service, at `url`.
#[derive(Debug, Clone)]
pub(crate) struct ScriptedUpstream {
    pub(crate) url: String,
    heard: Arc<Mutex<Vec<Heard>>>,
}

#[derive(Debug, Clone)]
struct Echo {
    name: &'static str,
    heard: Arc<Mutex<Vec<Heard>>>,
}

impl ScriptedUpstream {
    /// A service named `name` that answers each request 418, with its name in `x-upstream`,
    /// `x-answer: as-it-came` and the body it was sent.
    pub(crate) async fn echo(name: &'static str) -> Self {
        let heard: Arc<Mutex<Vec<Heard>>> = Arc::default();
        let app = Router::new().fallback(echo).with_state(Echo {
            name,
            heard: Arc::clone(&heard),
        });
        Self {
            url: serve(app).await,
            heard,
        }
    }

    /// A service that takes each request and never answers it.
    pub(crate) async fn silent() -> Self {
        let app = Router::new().fallback(std::future::pending::<Response>);
        Self {
            url: serve(app).await,
            heard: Arc::default(),
        }
    }

    /// What it heard, in order.
    pub(crate) fn heard(&self) -> Vec<Heard> {
        self.heard.lock().unwrap().clone()
    }
}

/// The address of a port nothing listens on.
pub(crate) async fn unreachable() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    url
}

async fn serve(app: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

async fn echo(State(echo): State<Echo>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    // A body cut on its way is no request to answer.
    let Ok(body) = axum::body::to_bytes(body, usize::MAX).await else {
        return Response::builder()
            .status(StatusCode::BAD_REQUEST)
            .body(Body::empty())
            .unwrap();
    };
    echo.heard.lock().unwrap().push(Heard {
        method: parts.method.to_string(),
        uri: parts.uri.to_string(),
        headers: parts.headers,
        body: body.clone(),
    });
    Response::builder()
        .status(StatusCode::IM_A_TEAPOT)
        .header("x-upstream", echo.name)
        .header("x-answer", "as-it-came")
        .body(Body::from(body))
        .unwrap()
}
