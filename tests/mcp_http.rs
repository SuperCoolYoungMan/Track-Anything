use std::time::Duration;

use rmcp::ServiceExt;
use rmcp::transport::StreamableHttpClientTransport;
use tokio::net::TcpListener;
use track_anything::mcp::{HttpServerOptions, serve_http_with_listener, serve_http_with_options};
use track_anything::{Config, TrackingService};

async fn spawn_http(options: HttpServerOptions) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let service = TrackingService::new(Config::default()).unwrap();
    let handle = tokio::spawn(async move {
        let _ = serve_http_with_listener(service, listener, options).await;
    });
    (format!("http://{addr}"), handle)
}

#[tokio::test]
async fn streamable_http_server_serves_mcp() -> anyhow::Result<()> {
    let (base, handle) = spawn_http(HttpServerOptions {
        bind: "127.0.0.1:0".into(),
        bearer_token: None,
        allowed_hosts: Vec::new(),
        allowed_origins: Vec::new(),
        insecure: false,
    })
    .await;

    let transport = StreamableHttpClientTransport::from_uri(format!("{base}/mcp"));
    let client = tokio::time::timeout(Duration::from_secs(10), ().serve(transport)).await??;
    assert_eq!(
        client
            .peer_info()
            .unwrap()
            .server_info
            .as_ref()
            .unwrap()
            .name,
        "track-anything"
    );
    let tools = tokio::time::timeout(Duration::from_secs(5), client.list_all_tools()).await??;
    assert!(tools.iter().any(|tool| tool.name == "scan_parcels"));
    assert!(tools.iter().any(|tool| tool.name == "watch_parcel"));
    client.cancel().await?;
    handle.abort();
    Ok(())
}

#[tokio::test]
async fn bearer_token_protects_mcp_endpoint() -> anyhow::Result<()> {
    let (base, handle) = spawn_http(HttpServerOptions {
        bind: "127.0.0.1:0".into(),
        bearer_token: Some("test-secret".into()),
        allowed_hosts: Vec::new(),
        allowed_origins: Vec::new(),
        insecure: false,
    })
    .await;

    let http = reqwest::Client::builder()
        .timeout(Duration::from_millis(500))
        .build()?;
    let mcp_url = format!("{base}/mcp");
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;

    let missing = http
        .post(&mcp_url)
        .header("content-type", "application/json")
        .body(body)
        .send()
        .await?;
    assert_eq!(missing.status(), reqwest::StatusCode::UNAUTHORIZED);
    assert_eq!(
        missing
            .headers()
            .get("www-authenticate")
            .and_then(|v| v.to_str().ok()),
        Some("Bearer")
    );

    let wrong = http
        .post(&mcp_url)
        .header("content-type", "application/json")
        .bearer_auth("wrong-secret")
        .body(body)
        .send()
        .await?;
    assert_eq!(wrong.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Scheme matching is case-insensitive.
    let authorized = http
        .post(&mcp_url)
        .header("content-type", "application/json")
        .header("authorization", "bearer test-secret")
        .body(body)
        .send()
        .await?;
    assert_ne!(authorized.status(), reqwest::StatusCode::UNAUTHORIZED);

    handle.abort();
    Ok(())
}

#[tokio::test]
async fn refuses_non_loopback_bind_without_token() {
    let service = TrackingService::new(Config::default()).unwrap();
    let err = serve_http_with_options(
        service,
        HttpServerOptions {
            bind: "0.0.0.0:0".into(),
            bearer_token: None,
            allowed_hosts: Vec::new(),
            allowed_origins: Vec::new(),
            insecure: false,
        },
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("non-loopback"));
}
