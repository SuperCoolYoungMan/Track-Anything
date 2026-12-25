use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::json;
use track_anything::{
    Config, Credentials, ErrorCode, TrackingService, TrackingStatus, WatchOptions,
};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn base_config() -> Config {
    Config {
        https_only: false,
        max_retries: 0,
        retry_base_delay: Duration::from_millis(1),
        ..Config::default()
    }
}

#[tokio::test]
async fn fedex_oauth_single_flight_and_401_invalidation() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    let token_calls = Arc::new(AtomicUsize::new(0));
    let track_calls = Arc::new(AtomicUsize::new(0));

    let tc = token_calls.clone();
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(move |_req: &wiremock::Request| {
            let n = tc.fetch_add(1, Ordering::SeqCst);
            ResponseTemplate::new(200).set_body_json(json!({
                "access_token": format!("tok-{n}"),
                "expires_in": 3600
            }))
        })
        .mount(&server)
        .await;

    let trc = track_calls.clone();
    Mock::given(method("POST"))
        .and(path("/track/v1/trackingnumbers"))
        .respond_with(move |req: &wiremock::Request| {
            let auth = req
                .headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            // First token fails with 401 once, forcing cache invalidation and retry.
            if auth == "Bearer tok-0" && trc.fetch_add(1, Ordering::SeqCst) == 5 {
                return ResponseTemplate::new(401).set_body_json(json!({"message": "expired"}));
            }
            ResponseTemplate::new(200).set_body_json(json!({
                "output": {
                    "completeTrackResults": [{
                        "trackResults": [{
                            "scanEvents": [{
                                "date": "2026-12-25T09:00:00",
                                "eventType": "IT",
                                "eventDescription": "In transit",
                                "scanLocation": {"city": "Seoul", "countryCode": "KR"}
                            }]
                        }]
                    }]
                }
            }))
        })
        .mount(&server)
        .await;

    let config = base_config()
        .with_credentials(Credentials {
            fedex_client_id: Some("id".into()),
            fedex_client_secret: Some("secret".into()),
            ..Credentials::default()
        })
        .with_endpoint_override("us.fedex", server.uri());
    let service = TrackingService::new(config)?;

    // Five concurrent cold-start lookups for distinct tracking numbers should only fetch one OAuth token.
    let mut handles = Vec::new();
    for i in 0..5 {
        let svc = service.clone();
        handles.push(tokio::spawn(async move {
            svc.track(format!("12345678901{i}"), Some("fedex")).await
        }));
    }
    for handle in handles {
        let result = handle.await??;
        assert_eq!(result.status, TrackingStatus::InTransit);
    }
    assert_eq!(token_calls.load(Ordering::SeqCst), 1);

    // 6th call sees tok-0 rejected with 401, invalidates, fetches tok-1, and succeeds.
    let refreshed = service.track("123456789019", Some("fedex")).await?;
    assert_eq!(refreshed.status, TrackingStatus::InTransit);
    assert_eq!(token_calls.load(Ordering::SeqCst), 2);
    Ok(())
}

#[tokio::test]
async fn ups_forwards_explicit_cookie_and_xsrf_without_global_jar() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/track"))
        .respond_with(
            ResponseTemplate::new(200)
                .append_header("set-cookie", "X-XSRF-TOKEN-ST=xsrf-abc; Path=/")
                .append_header("set-cookie", "SESSION=sess-123; Path=/; HttpOnly")
                .set_body_string("<html></html>"),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/Track/GetStatus"))
        .and(header("x-xsrf-token", "xsrf-abc"))
        .and(header(
            "cookie",
            "X-XSRF-TOKEN-ST=xsrf-abc; SESSION=sess-123",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "trackDetails": [{
                "shipmentProgressActivities": [{
                    "gmtDate": "12/25/2026",
                    "gmtTime": "10:00:00",
                    "activityScan": "Delivered"
                }]
            }]
        })))
        .mount(&server)
        .await;

    let config = base_config()
        .with_endpoint_override("us.ups.page", format!("{}/track", server.uri()))
        .with_endpoint_override(
            "us.ups.api",
            format!("{}/api/Track/GetStatus", server.uri()),
        );
    let service = TrackingService::new(config)?;
    let result = service.track("1Z12345E0205271688", Some("ups")).await?;
    assert_eq!(result.status, TrackingStatus::Delivered);
    assert!(result.delivered);
    Ok(())
}

#[tokio::test]
async fn cj_caches_csrf_and_refreshes_on_403() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    let entry_calls = Arc::new(AtomicUsize::new(0));
    let ec = entry_calls.clone();
    Mock::given(method("GET"))
        .and(path("/entry"))
        .respond_with(move |_req: &wiremock::Request| {
            let n = ec.fetch_add(1, Ordering::SeqCst);
            ResponseTemplate::new(200)
                .insert_header("set-cookie", format!("JSESSIONID=s{n}; Path=/"))
                .set_body_string(format!(r#"<input name="_csrf" value="csrf{n}">"#))
        })
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/detail"))
        .respond_with(|req: &wiremock::Request| {
            let cookie = req
                .headers
                .get("cookie")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if cookie.contains("JSESSIONID=s0") && req.url.as_str().contains("1234567891") {
                return ResponseTemplate::new(403).set_body_string("stale csrf");
            }
            ResponseTemplate::new(200).set_body_json(json!({
                "parcelDetailResultMap": {
                    "resultList": [
                        {"dTime": "2026-12-25 11:00:00", "regBranNm": "서울", "crgSt": "82", "scanNm": "배송출발"}
                    ]
                }
            }))
        })
        .mount(&server)
        .await;

    let config = base_config()
        .with_endpoint_override("kr.cjlogistics.entry", format!("{}/entry", server.uri()))
        .with_endpoint_override("kr.cjlogistics.detail", format!("{}/detail", server.uri()));
    let service = TrackingService::new(config)?;

    // First lookup populates session cache.
    let first = service.track("1234567890", Some("cj")).await?;
    assert_eq!(first.status, TrackingStatus::OutForDelivery);
    assert_eq!(entry_calls.load(Ordering::SeqCst), 1);

    // Second lookup hits stale session 403, refreshes CSRF/cookie, and succeeds.
    let second = service.track("1234567891", Some("cj")).await?;
    assert_eq!(second.status, TrackingStatus::OutForDelivery);
    assert_eq!(entry_calls.load(Ordering::SeqCst), 2);
    Ok(())
}

#[tokio::test]
async fn daesin_decodes_euc_kr_response() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    let html = r#"<div id="printarea">
      <table><tr><td>홍길동</td><td>x</td><td>김철수</td><td>x</td></tr></table>
      <table><tr><th>h</th></tr>
      <tr><td>발송취급점</td><td>서울점</td><td>x</td><td>2026-12-25 09:00</td><td></td><td>배송중</td></tr>
      </table></div>"#;
    let (bytes, _, _) = encoding_rs::EUC_KR.encode(html);
    Mock::given(method("POST"))
        .and(path("/freight"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes.into_owned()))
        .mount(&server)
        .await;

    let config =
        base_config().with_endpoint_override("kr.daesin", format!("{}/freight", server.uri()));
    let service = TrackingService::new(config)?;
    let result = service.track("1234567890", Some("daesin")).await?;
    assert_eq!(result.events[0].location.as_deref(), Some("서울점"));
    Ok(())
}

#[tokio::test]
async fn cache_single_flight_and_watch_cache_bypass() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    let calls = Arc::new(AtomicUsize::new(0));
    let cc = calls.clone();
    Mock::given(method("GET"))
        .and(path("/trace"))
        .respond_with(move |_req: &wiremock::Request| {
            let n = cc.fetch_add(1, Ordering::SeqCst);
            let status = if n >= 1 { "배달완료" } else { "배송중" };
            ResponseTemplate::new(200).set_body_string(format!(
                r#"<html><table id="processTable"><tbody>
                  <tr><td>2026-12-25</td><td>09:00</td><td>서울</td><td>{status}</td></tr>
                </tbody></table></html>"#
            ))
        })
        .mount(&server)
        .await;

    let config = Config {
        cache_ttl: Duration::from_secs(60),
        ..base_config()
    }
    .with_endpoint_override("kr.epost", format!("{}/trace", server.uri()));
    let service = TrackingService::new(config)?;

    // First call hits upstream; second call returns cached=true without hitting upstream.
    let first = service.track("1111111111111", Some("epost")).await?;
    assert!(!first.cached);
    assert_eq!(first.status, TrackingStatus::InTransit);
    let second = service.track("1111111111111", Some("epost")).await?;
    assert!(second.cached);
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Watch must bypass the 60s cache and observe the transition to Delivered.
    let watched = service
        .watch(
            "1111111111111",
            WatchOptions {
                carriers: Some(vec!["epost".into()]),
                max_rounds: 3,
                interval_ms: 0,
                concurrency: 1,
                max_total_ms: None,
                verbose: false,
            },
        )
        .await?;
    assert!(watched.delivered);
    assert_eq!(watched.rounds_completed, 1);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    // Compact watch response omits full nested result in each attempt.
    assert!(watched.scans[0].attempts[0].result.is_none());
    assert!(watched.scans[0].attempts[0].delivered == Some(true));
    Ok(())
}

#[tokio::test]
async fn auto_track_surfaces_retryable_upstream_error() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503).set_body_string("unavailable"))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503).set_body_string("unavailable"))
        .mount(&server)
        .await;

    let config = base_config()
        .with_endpoint_override("us.ups.page", format!("{}/track", server.uri()))
        .with_endpoint_override("us.ups.api", format!("{}/api", server.uri()))
        .with_endpoint_override("cn.cainiao.global", format!("{}/cainiao", server.uri()));
    let service = TrackingService::new(config)?;
    let err = service.track("1Z12345E0205271688", None).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Upstream);
    assert!(err.is_retryable());
    Ok(())
}
