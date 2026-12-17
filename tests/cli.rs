use assert_cmd::Command;
use serde_json::Value;

#[test]
fn prints_version() -> anyhow::Result<()> {
    let output = Command::cargo_bin("track-anything")?
        .arg("--version")
        .output()?;
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(stdout.contains(env!("CARGO_PKG_VERSION")));
    Ok(())
}

#[test]
fn lists_carriers_as_json() -> anyhow::Result<()> {
    let output = Command::cargo_bin("track-anything")?
        .args(["carriers", "--json"])
        .output()?;
    assert!(output.status.success());
    let carriers: Value = serde_json::from_slice(&output.stdout)?;
    let carriers = carriers.as_array().unwrap();
    assert!(carriers.len() >= 19);
    assert_eq!(
        carriers
            .iter()
            .filter(|carrier| carrier["support"] == "api")
            .count(),
        19
    );
    assert!(
        carriers
            .iter()
            .any(|carrier| carrier["id"] == "kr.cjlogistics")
    );
    assert!(
        carriers
            .iter()
            .any(|carrier| carrier["id"] == "jp.japanpost")
    );
    Ok(())
}

#[test]
fn detects_ups_and_cainiao() -> anyhow::Result<()> {
    let output = Command::cargo_bin("track-anything")?
        .args(["detect", "1Z12345E0205271688", "--json"])
        .output()?;
    assert!(output.status.success());
    let carriers: Value = serde_json::from_slice(&output.stdout)?;
    let ids = carriers
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|carrier| carrier["id"].as_str())
        .collect::<Vec<_>>();
    assert!(ids.contains(&"us.ups"));
    assert!(ids.contains(&"cn.cainiao.global"));
    Ok(())
}

#[test]
fn prints_official_url() -> anyhow::Result<()> {
    let output = Command::cargo_bin("track-anything")?
        .args(["url", "123456789012", "--carrier", "fedex"])
        .output()?;
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(stdout.starts_with("https://www.fedex.com/"));
    Ok(())
}

#[test]
fn prints_url_only_carrier_url() -> anyhow::Result<()> {
    let output = Command::cargo_bin("track-anything")?
        .args(["url", "1234567890", "--carrier", "japanpost"])
        .output()?;
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(stdout.contains("japanpost.jp"));
    Ok(())
}

#[test]
fn missing_credentials_are_structured_and_exit_two() -> anyhow::Result<()> {
    let output = Command::cargo_bin("track-anything")?
        .args(["track", "123456789012", "--carrier", "fedex", "--json"])
        .env_remove("FEDEX_CLIENT_ID")
        .env_remove("FEDEX_CLIENT_SECRET")
        .output()?;
    assert_eq!(output.status.code(), Some(2));
    let error: Value = serde_json::from_slice(&output.stderr)?;
    assert_eq!(error["error"]["code"], "authentication_required");
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("FEDEX_CLIENT_ID")
    );
    Ok(())
}
