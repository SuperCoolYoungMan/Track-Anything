use std::net::TcpListener;
use std::process::Stdio;
use std::time::Duration;

use rmcp::ServiceExt;
use rmcp::transport::StreamableHttpClientTransport;
use tokio::process::Command;
use tokio::time::sleep;

fn free_addr() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    addr.to_string()
}

#[tokio::test]
async fn streamable_http_server_serves_mcp() -> anyhow::Result<()> {
    let addr = free_addr();
    let mut child = Command::new(env!("CARGO_BIN_EXE_track-anything-mcp"));
    child
        .args(["--transport", "http", "--bind", &addr])
        .env("RUST_LOG", "error")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = child.spawn()?;

    let http = reqwest::Client::builder()
        .timeout(Duration::from_millis(300))
        .build()?;
    let health_url = format!("http://{addr}/healthz");
    let mut healthy = false;
    for _ in 0..50 {
        if let Ok(response) = http.get(&health_url).send().await
            && response.status().is_success()
        {
            healthy = true;
            break;
        }
        sleep(Duration::from_millis(100)).await;
    }
    assert!(healthy, "HTTP server did not become healthy");

    let transport = StreamableHttpClientTransport::from_uri(format!("http://{addr}/mcp"));
    let client = tokio::time::timeout(Duration::from_secs(10), ().serve(transport)).await??;
    let tools = tokio::time::timeout(Duration::from_secs(5), client.list_all_tools()).await??;
    assert!(tools.iter().any(|tool| tool.name == "scan_parcels"));
    client.cancel().await?;
    child.kill().await?;
    Ok(())
}

#[tokio::test]
async fn bearer_token_protects_mcp_endpoint() -> anyhow::Result<()> {
    let addr = free_addr();
    let mut child = Command::new(env!("CARGO_BIN_EXE_track-anything-mcp"));
    child
        .args(["--transport", "http", "--bind", &addr])
        .env("RUST_LOG", "error")
        .env("TRACK_ANYTHING_HTTP_BEARER_TOKEN", "test-secret")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = child.spawn()?;

    let http = reqwest::Client::builder()
        .timeout(Duration::from_millis(500))
        .build()?;
    let health_url = format!("http://{addr}/healthz");
    let mut healthy = false;
    for _ in 0..50 {
        if let Ok(response) = http.get(&health_url).send().await
            && response.status().is_success()
        {
            healthy = true;
            break;
        }
        sleep(Duration::from_millis(100)).await;
    }
    assert!(healthy, "HTTP server did not become healthy");

    let mcp_url = format!("http://{addr}/mcp");
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
    let unauthorized = http
        .post(&mcp_url)
        .header("content-type", "application/json")
        .body(body)
        .send()
        .await?;
    assert_eq!(unauthorized.status(), reqwest::StatusCode::UNAUTHORIZED);

    let authorized = http
        .post(&mcp_url)
        .header("content-type", "application/json")
        .bearer_auth("test-secret")
        .body(body)
        .send()
        .await?;
    assert_ne!(authorized.status(), reqwest::StatusCode::UNAUTHORIZED);

    child.kill().await?;
    Ok(())
}
