use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use track_anything::Config;
use track_anything::http::HttpClient;

async fn flaky(State(calls): State<Arc<AtomicUsize>>) -> impl IntoResponse {
    if calls.fetch_add(1, Ordering::SeqCst) == 0 {
        (StatusCode::INTERNAL_SERVER_ERROR, "try again")
    } else {
        (StatusCode::OK, "recovered")
    }
}

async fn always_fails(State(calls): State<Arc<AtomicUsize>>) -> impl IntoResponse {
    calls.fetch_add(1, Ordering::SeqCst);
    (StatusCode::INTERNAL_SERVER_ERROR, "down")
}

#[tokio::test]
async fn retries_retryable_http_statuses() -> anyhow::Result<()> {
    let calls = Arc::new(AtomicUsize::new(0));
    let app = axum::Router::new()
        .route("/flaky", get(flaky))
        .with_state(calls.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let config = Config {
        max_retries: 1,
        retry_base_delay: Duration::from_millis(1),
        ..Config::default()
    };
    let client = HttpClient::new(Arc::new(config))?;
    let body = client.get_text(format!("http://{addr}/flaky")).await?;
    assert_eq!(body, "recovered");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    Ok(())
}

#[tokio::test]
async fn circuit_breaker_stops_hammering_failed_hosts() -> anyhow::Result<()> {
    let calls = Arc::new(AtomicUsize::new(0));
    let app = axum::Router::new()
        .route("/down", get(always_fails))
        .with_state(calls.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let config = Config {
        max_retries: 0,
        circuit_breaker_threshold: 1,
        circuit_breaker_cooldown: Duration::from_secs(60),
        ..Config::default()
    };
    let client = HttpClient::new(Arc::new(config))?;
    let first = client
        .get_text(format!("http://{addr}/down"))
        .await
        .unwrap_err();
    assert_eq!(first.code, track_anything::ErrorCode::Upstream);

    let second = client
        .get_text(format!("http://{addr}/down"))
        .await
        .unwrap_err();
    assert!(second.message.contains("circuit breaker open"));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    Ok(())
}
