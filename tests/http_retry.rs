use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use track_anything::http::{HttpClient, HttpRequest};
use track_anything::{Config, ErrorCode};

fn test_config() -> Config {
    Config {
        https_only: false,
        retry_base_delay: Duration::from_millis(1),
        ..Config::default()
    }
}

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

async fn half_open_server(State(calls): State<Arc<AtomicUsize>>) -> impl IntoResponse {
    let n = calls.fetch_add(1, Ordering::SeqCst);
    if n == 0 {
        (StatusCode::INTERNAL_SERVER_ERROR, "down")
    } else {
        (StatusCode::OK, "back")
    }
}

async fn rate_limited(State(calls): State<Arc<AtomicUsize>>) -> Response {
    if calls.fetch_add(1, Ordering::SeqCst) == 0 {
        let mut resp = (StatusCode::TOO_MANY_REQUESTS, "slow down").into_response();
        resp.headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from_static("0"));
        resp
    } else {
        (StatusCode::OK, "ok").into_response()
    }
}

async fn forbidden() -> impl IntoResponse {
    (StatusCode::FORBIDDEN, "<html>captcha</html>")
}

async fn big_chunked() -> Response {
    let chunks = vec![
        Ok::<_, std::io::Error>(axum::body::Bytes::from(vec![b'a'; 1024])),
        Ok(axum::body::Bytes::from(vec![b'b'; 1024])),
    ];
    Response::builder()
        .status(StatusCode::OK)
        .body(Body::from_stream(futures::stream::iter(chunks)))
        .unwrap()
}

async fn redirect_external() -> Response {
    Response::builder()
        .status(StatusCode::FOUND)
        .header(header::LOCATION, "https://evil.example.invalid/steal")
        .body(Body::empty())
        .unwrap()
}

async fn start_server(app: axum::Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn retries_retryable_http_statuses() -> anyhow::Result<()> {
    let calls = Arc::new(AtomicUsize::new(0));
    let base = start_server(
        axum::Router::new()
            .route("/flaky", get(flaky))
            .with_state(calls.clone()),
    )
    .await;

    let config = Config {
        max_retries: 1,
        ..test_config()
    };
    let client = HttpClient::new(Arc::new(config))?;
    let body = client.get_text(format!("{base}/flaky")).await?;
    assert_eq!(body, "recovered");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    Ok(())
}

#[tokio::test]
async fn retries_429_honoring_retry_after() -> anyhow::Result<()> {
    let calls = Arc::new(AtomicUsize::new(0));
    let base = start_server(
        axum::Router::new()
            .route("/rl", get(rate_limited))
            .with_state(calls.clone()),
    )
    .await;

    let config = Config {
        max_retries: 1,
        ..test_config()
    };
    let client = HttpClient::new(Arc::new(config))?;
    let body = client.get_text(format!("{base}/rl")).await?;
    assert_eq!(body, "ok");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    Ok(())
}

#[tokio::test]
async fn maps_403_to_blocked_unless_credentials_were_sent() -> anyhow::Result<()> {
    let base = start_server(axum::Router::new().route("/403", get(forbidden))).await;
    let client = HttpClient::new(Arc::new(test_config()))?;

    let scraper_err = client.get(format!("{base}/403")).await.unwrap_err();
    assert_eq!(scraper_err.code, ErrorCode::Blocked);
    assert!(!scraper_err.message.contains("captcha"));

    let cred_err = client
        .request(HttpRequest::get(format!("{base}/403")).with_credentials())
        .await
        .unwrap_err();
    assert_eq!(cred_err.code, ErrorCode::AuthenticationRequired);
    Ok(())
}

#[tokio::test]
async fn enforces_response_size_limit_on_chunked_body() -> anyhow::Result<()> {
    let base = start_server(axum::Router::new().route("/big", get(big_chunked))).await;
    let config = Config {
        max_response_bytes: 1_500,
        max_retries: 0,
        ..test_config()
    };
    let client = HttpClient::new(Arc::new(config))?;
    let err = client.get(format!("{base}/big")).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Http);
    assert!(err.message.contains("size limit"));
    Ok(())
}

#[tokio::test]
async fn blocks_cross_host_and_credentialed_redirects() -> anyhow::Result<()> {
    let base = start_server(axum::Router::new().route("/redir", get(redirect_external))).await;
    let client = HttpClient::new(Arc::new(test_config()))?;

    let err = client.get(format!("{base}/redir")).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Http);

    let resp = client
        .request(
            HttpRequest::get(format!("{base}/redir"))
                .header("DHL-API-Key", "secret")
                .with_credentials(),
        )
        .await
        .unwrap_err();
    assert_eq!(resp.code, ErrorCode::Http);
    Ok(())
}

#[tokio::test]
async fn circuit_breaker_counts_logical_requests_and_recovers_via_half_open() -> anyhow::Result<()>
{
    let calls = Arc::new(AtomicUsize::new(0));
    let base = start_server(
        axum::Router::new()
            .route("/down", get(always_fails))
            .route("/recover", get(half_open_server))
            .with_state(calls.clone()),
    )
    .await;

    // With threshold=2 and max_retries=1, one failed logical request (2 HTTP attempts)
    // must NOT open the circuit yet.
    let config = Config {
        max_retries: 1,
        circuit_breaker_threshold: 2,
        circuit_breaker_cooldown: Duration::from_secs(60),
        ..test_config()
    };
    let client = HttpClient::new(Arc::new(config))?;
    let _ = client.get(format!("{base}/down")).await.unwrap_err();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let _ = client.get(format!("{base}/down")).await.unwrap_err();
    assert_eq!(calls.load(Ordering::SeqCst), 4);

    // Third logical call must be rejected immediately without hitting the server.
    let blocked = client.get(format!("{base}/down")).await.unwrap_err();
    assert!(blocked.message.contains("circuit breaker open"));
    assert_eq!(calls.load(Ordering::SeqCst), 4);

    // Separate test with short cooldown verifies half-open single probe recovery.
    let recover_calls = Arc::new(AtomicUsize::new(0));
    let recover_base = start_server(
        axum::Router::new()
            .route("/recover", get(half_open_server))
            .with_state(recover_calls.clone()),
    )
    .await;
    let config = Config {
        max_retries: 0,
        circuit_breaker_threshold: 1,
        circuit_breaker_cooldown: Duration::from_millis(20),
        ..test_config()
    };
    let client = HttpClient::new(Arc::new(config))?;
    let _ = client
        .get(format!("{recover_base}/recover"))
        .await
        .unwrap_err();
    tokio::time::sleep(Duration::from_millis(30)).await;
    let body = client.get_text(format!("{recover_base}/recover")).await?;
    assert_eq!(body, "back");
    assert_eq!(recover_calls.load(Ordering::SeqCst), 2);
    Ok(())
}
