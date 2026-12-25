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

    // Verify serverInfo reports track-anything, not rmcp.
    let peer_info = client.peer_info().expect("peer info after initialize");
    let server_info = peer_info.server_info.as_ref().expect("server_info");
    assert_eq!(server_info.name, "track-anything");
    assert_eq!(server_info.version, env!("CARGO_PKG_VERSION"));

    let tools = tokio::time::timeout(Duration::from_secs(5), client.list_all_tools()).await??;
    let names = tools
        .iter()
        .map(|tool| tool.name.to_string())
        .collect::<Vec<_>>();
    assert!(names.iter().any(|name| name == "track_parcel"));
    assert!(names.iter().any(|name| name == "scan_parcel"));
    assert!(names.iter().any(|name| name == "watch_parcel"));
    assert!(names.iter().any(|name| name == "track_parcels"));

    // All schemas must be portable (no $ref, no uint formats).
    for tool in &tools {
        assert!(tool.annotations.is_some());
        assert!(tool.output_schema.is_some());
        let input = serde_json::to_string(&tool.input_schema)?;
        assert!(!input.contains("$ref"));
        assert!(!input.contains("\"uint"));
    }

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

    // Non-ASCII tracking number must return a structured error instead of crashing the server.
    let bad_args = json!({"tracking_number": "한123456789012345"})
        .as_object()
        .unwrap()
        .clone();
    let bad_result = tokio::time::timeout(
        Duration::from_secs(5),
        client.call_tool(CallToolRequestParams::new("track_parcel").with_arguments(bad_args)),
    )
    .await??;
    assert_eq!(bad_result.is_error, Some(true));
    assert_eq!(
        bad_result.structured_content.unwrap()["error"]["code"],
        "invalid_tracking_number"
    );

    // Unknown field (e.g. typo carrier_id) must be rejected instead of silently ignored.
    let typo_args = json!({"tracking_number": "1234567890", "carrier_id": "cj"})
        .as_object()
        .unwrap()
        .clone();
    let typo_result = client
        .call_tool(CallToolRequestParams::new("track_parcel").with_arguments(typo_args))
        .await;
    assert!(
        typo_result.as_ref().is_err()
            || typo_result
                .as_ref()
                .ok()
                .is_some_and(|r| r.is_error == Some(true)),
        "expected unknown field error, got {typo_result:?}"
    );

    let info = tokio::time::timeout(
        Duration::from_secs(5),
        client.call_tool(CallToolRequestParams::new("server_info")),
    )
    .await??;
    let info = info.structured_content.expect("server info");
    assert_eq!(info["name"], "track-anything");
    assert_eq!(info["version"], env!("CARGO_PKG_VERSION"));
    assert!(info["carrier_count"].as_u64().unwrap() >= 19);
    assert_eq!(info["api_carrier_count"], 19);

    client.cancel().await?;
    Ok(())
}
