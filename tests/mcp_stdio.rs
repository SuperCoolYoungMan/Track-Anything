use std::time::Duration;

use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::transport::{ConfigureCommandExt, TokioChildProcess};
use serde_json::json;
use tokio::process::Command;

#[tokio::test]
async fn stdio_server_lists_and_calls_tools() -> anyhow::Result<()> {
    let command = Command::new(env!("CARGO_BIN_EXE_track-anything-mcp"));
    let client = tokio::time::timeout(
        Duration::from_secs(20),
        ().serve(TokioChildProcess::new(command.configure(|command| {
            command.env("RUST_LOG", "error");
        }))?),
    )
    .await??;

    let tools = tokio::time::timeout(Duration::from_secs(5), client.list_all_tools()).await??;
    let names = tools
        .iter()
        .map(|tool| tool.name.to_string())
        .collect::<Vec<_>>();
    assert!(names.iter().any(|name| name == "track_parcel"));
    assert!(names.iter().any(|name| name == "scan_parcel"));
    assert!(names.iter().any(|name| name == "track_parcels"));

    let arguments = json!({"tracking_number": "1Z12345E0205271688"})
        .as_object()
        .unwrap()
        .clone();
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        client.call_tool(CallToolRequestParams::new("detect_carrier").with_arguments(arguments)),
    )
    .await??;
    let structured = result.structured_content.expect("structured content");
    assert_eq!(structured["tracking_number"], "1Z12345E0205271688");
    assert!(
        structured["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .any(|carrier| carrier["id"] == "us.ups")
    );

    let info = tokio::time::timeout(
        Duration::from_secs(5),
        client.call_tool(CallToolRequestParams::new("server_info")),
    )
    .await??;
    let info = info.structured_content.expect("server info");
    assert_eq!(info["version"], env!("CARGO_PKG_VERSION"));
    assert!(info["carrier_count"].as_u64().unwrap() >= 19);
    assert_eq!(info["api_carrier_count"], 19);

    client.cancel().await?;
    Ok(())
}
