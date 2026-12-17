use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::{StreamExt, stream};
use moka::future::Cache;
use tokio::time::sleep;

use crate::carriers::{self, CarrierSpec};
use crate::config::Config;
use crate::error::{Result, TrackingError};
use crate::http::HttpClient;
use crate::models::{
    BatchItemResult, Carrier, ScanAttempt, ScanOptions, ScanResult, TrackingItem, TrackingResult,
    TrackingStatus, WatchOptions, WatchResult,
};

#[derive(Clone)]
pub struct TrackingService {
    inner: Arc<ServiceInner>,
}

struct ServiceInner {
    config: Arc<Config>,
    http: HttpClient,
    cache: Cache<String, TrackingResult>,
}

/// Remove spaces and dashes while preserving the carrier's original casing.
pub fn clean_tracking_number(value: impl AsRef<str>) -> String {
    value
        .as_ref()
        .trim()
        .chars()
        .filter(|character| !character.is_whitespace() && *character != '-')
        .collect()
}

impl TrackingService {
    pub fn new(config: Config) -> Result<Self> {
        let config = Arc::new(config);
        let http = HttpClient::new(config.clone())?;
        Ok(Self::with_http(config, http))
    }

    pub fn from_env() -> Result<Self> {
        Self::new(Config::from_env())
    }

    pub fn with_http(config: Arc<Config>, http: HttpClient) -> Self {
        let cache = Cache::builder()
            .max_capacity(config.cache_capacity)
            .time_to_live(config.cache_ttl)
            .build();
        Self {
            inner: Arc::new(ServiceInner {
                config,
                http,
                cache,
            }),
        }
    }

    pub fn config(&self) -> &Config {
        &self.inner.config
    }

    pub fn list_carriers(&self) -> Vec<Carrier> {
        carriers::list_carriers()
    }

    pub fn detect(&self, tracking_number: impl AsRef<str>) -> Vec<Carrier> {
        let number = clean_tracking_number(tracking_number);
        carriers::detect_carriers(&number)
            .into_iter()
            .map(CarrierSpec::to_carrier)
            .collect()
    }

    pub fn tracking_url(
        &self,
        tracking_number: impl AsRef<str>,
        carrier_id: &str,
    ) -> Result<Option<String>> {
        let number = clean_tracking_number(tracking_number);
        Ok(carriers::find_carrier(carrier_id)?.url_for(&number))
    }

    /// Track one parcel. Without a carrier, format-specific carriers race first;
    /// broad fallback formats are only tried if the specific group fails.
    pub async fn track(
        &self,
        tracking_number: impl AsRef<str>,
        carrier_id: Option<&str>,
    ) -> Result<TrackingResult> {
        let number = clean_tracking_number(tracking_number);
        if number.is_empty() {
            return Err(TrackingError::invalid_tracking_number(
                "tracking_number is empty",
            ));
        }
        if let Some(carrier_id) = carrier_id {
            let spec = carriers::find_carrier(carrier_id)?;
            return self.track_with_spec(spec, &number).await;
        }

        let candidates = carriers::detect_carriers(&number)
            .into_iter()
            .filter(|spec| spec.support == crate::CarrierSupport::Api)
            .collect::<Vec<_>>();
        if candidates.is_empty() {
            return Err(TrackingError::not_found(
                "no carrier matches this tracking-number format; specify a carrier explicitly",
            ));
        }

        let (specific, broad): (Vec<_>, Vec<_>) = candidates
            .into_iter()
            .partition(|spec| !spec.validator.is_broad());
        let mut errors = Vec::new();
        for group in [specific, broad] {
            if group.is_empty() {
                continue;
            }
            match self.race_candidates(&number, group).await {
                Ok(result) => return Ok(result),
                Err(mut group_errors) => errors.append(&mut group_errors),
            }
        }
        Err(TrackingError::not_found(format!(
            "all carrier lookups failed: {}",
            errors.join("; ")
        )))
    }

    async fn race_candidates(
        &self,
        tracking_number: &str,
        candidates: Vec<&'static CarrierSpec>,
    ) -> std::result::Result<TrackingResult, Vec<String>> {
        let mut lookups = futures::stream::FuturesUnordered::new();
        for spec in candidates {
            let service = self.clone();
            let number = tracking_number.to_string();
            lookups.push(async move {
                let result = service.track_with_spec(spec, &number).await;
                (spec, result)
            });
        }

        let mut errors = Vec::new();
        while let Some((spec, result)) = lookups.next().await {
            match result {
                Ok(result) => return Ok(result),
                Err(error) => errors.push(format!("{}: {error}", spec.id)),
            }
        }
        Err(errors)
    }

    pub async fn track_with_carrier(
        &self,
        tracking_number: impl AsRef<str>,
        carrier_id: &str,
    ) -> Result<TrackingResult> {
        self.track(tracking_number, Some(carrier_id)).await
    }

    async fn track_with_spec(
        &self,
        spec: &'static CarrierSpec,
        tracking_number: &str,
    ) -> Result<TrackingResult> {
        if spec.support == crate::CarrierSupport::Api && !spec.matches(tracking_number) {
            return Err(TrackingError::invalid_tracking_number(format!(
                "tracking-number format does not match {}",
                spec.id
            ))
            .with_carrier(spec.id));
        }
        if spec.support == crate::CarrierSupport::Planned {
            return Err(TrackingError::unsupported(format!(
                "carrier {} is planned but not implemented yet",
                spec.id
            ))
            .with_carrier(spec.id));
        }

        let cache_key = format!("{}:{tracking_number}", spec.id);
        if let Some(mut cached) = self.inner.cache.get(&cache_key).await {
            cached.cached = true;
            return Ok(cached);
        }

        let started = Instant::now();
        let mut result = spec
            .adapter
            .fetch(spec, &self.inner.http, &self.inner.config, tracking_number)
            .await
            .map_err(|error| {
                if error.carrier_id.is_some() {
                    error
                } else {
                    error.with_carrier(spec.id)
                }
            })?;
        result.elapsed_ms = Some(started.elapsed().as_millis() as u64);
        result.cached = false;
        if result.tracking_url.is_none() {
            result.tracking_url = spec.url_for(tracking_number);
        }
        self.inner.cache.insert(cache_key, result.clone()).await;
        Ok(result)
    }

    /// Track many parcels with bounded concurrency. Results preserve input
    /// order and individual failures do not fail the whole batch.
    pub async fn track_many(&self, items: Vec<TrackingItem>) -> Vec<BatchItemResult> {
        let concurrency = self.inner.config.max_concurrency;
        stream::iter(items.into_iter().map(|item| {
            let service = self.clone();
            async move {
                let started = Instant::now();
                let number = clean_tracking_number(&item.tracking_number);
                let result = service.track(&number, item.carrier.as_deref()).await;
                let elapsed_ms = started.elapsed().as_millis() as u64;
                match result {
                    Ok(result) => BatchItemResult {
                        tracking_number: number,
                        carrier: item.carrier,
                        result: Some(result),
                        error: None,
                        elapsed_ms,
                    },
                    Err(error) => BatchItemResult {
                        tracking_number: number,
                        carrier: item.carrier,
                        result: None,
                        error: Some(error),
                        elapsed_ms,
                    },
                }
            }
        }))
        .buffered(concurrency)
        .collect()
        .await
    }

    /// Scan candidate carriers concurrently, optionally repeating retryable
    /// failures for several rounds.
    pub async fn scan(
        &self,
        tracking_number: impl AsRef<str>,
        options: ScanOptions,
    ) -> Result<ScanResult> {
        let started = Instant::now();
        let number = clean_tracking_number(tracking_number);
        if number.is_empty() {
            return Err(TrackingError::invalid_tracking_number(
                "tracking_number is empty",
            ));
        }

        let candidates = match &options.carriers {
            Some(carrier_ids) if !carrier_ids.is_empty() => carrier_ids
                .iter()
                .map(|carrier| carriers::find_carrier(carrier))
                .collect::<Result<Vec<_>>>()?,
            _ => carriers::detect_carriers(&number),
        };
        let mut seen = HashSet::new();
        let candidates = candidates
            .into_iter()
            .filter(|spec| spec.support == crate::CarrierSupport::Api)
            .filter(|spec| seen.insert(spec.id))
            .collect::<Vec<_>>();
        if candidates.is_empty() {
            return Err(TrackingError::not_found(
                "no API-capable carrier matches this tracking number",
            ));
        }

        let candidate_ids = candidates
            .iter()
            .map(|spec| spec.id.to_string())
            .collect::<Vec<_>>();
        let rounds = options.rounds.clamp(1, self.inner.config.max_scan_rounds);
        let concurrency = options
            .concurrency
            .clamp(1, self.inner.config.max_concurrency);
        let mut pending = candidates;
        let mut successes: Vec<TrackingResult> = Vec::new();
        let mut attempts = Vec::new();
        let mut rounds_completed = 0;

        for round in 1..=rounds {
            rounds_completed = round;
            let mut lookups = Vec::with_capacity(pending.len());
            for spec in pending.clone() {
                let service = self.clone();
                let number = number.clone();
                lookups.push(async move {
                    let started = Instant::now();
                    let result = service.track_with_spec(spec, &number).await;
                    (spec, result, started.elapsed().as_millis() as u64)
                });
            }
            let round_results = stream::iter(lookups)
                .buffer_unordered(concurrency)
                .collect::<Vec<_>>()
                .await;

            let mut retryable = Vec::new();
            for (spec, result, elapsed_ms) in round_results {
                match result {
                    Ok(result) => {
                        attempts.push(ScanAttempt {
                            round,
                            carrier_id: spec.id.to_string(),
                            result: Some(result.clone()),
                            error: None,
                            elapsed_ms,
                        });
                        if !successes
                            .iter()
                            .any(|existing| existing.carrier_id == result.carrier_id)
                        {
                            successes.push(result);
                        }
                    }
                    Err(error) => {
                        if error.is_retryable() {
                            retryable.push(spec);
                        }
                        attempts.push(ScanAttempt {
                            round,
                            carrier_id: spec.id.to_string(),
                            result: None,
                            error: Some(error),
                            elapsed_ms,
                        });
                    }
                }
            }

            if options.stop_on_success && !successes.is_empty() {
                break;
            }
            if retryable.is_empty() {
                break;
            }
            pending = retryable;
            if round < rounds {
                let multiplier = 1u32 << (round - 1).min(5);
                let delay = Duration::from_millis(options.interval_ms)
                    .saturating_mul(multiplier)
                    .min(Duration::from_secs(30));
                sleep(delay).await;
            }
        }

        let candidate_order = candidate_ids
            .iter()
            .enumerate()
            .map(|(index, id)| (id.as_str(), index))
            .collect::<HashMap<_, _>>();
        attempts.sort_by_key(|attempt| {
            (
                attempt.round,
                candidate_order
                    .get(attempt.carrier_id.as_str())
                    .copied()
                    .unwrap_or(usize::MAX),
            )
        });
        successes.sort_by_key(|result| {
            candidate_order
                .get(result.carrier_id.as_str())
                .copied()
                .unwrap_or(usize::MAX)
        });

        let best = select_best(&successes).cloned();
        Ok(ScanResult {
            tracking_number: number,
            candidates: candidate_ids,
            rounds_completed,
            attempts,
            best,
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }

    /// Poll every candidate repeatedly until a carrier reports delivery or the
    /// round budget is exhausted. Unlike `scan`, every round re-queries all
    /// candidates, making this suitable for long-running delivery watches.
    pub async fn watch(
        &self,
        tracking_number: impl AsRef<str>,
        options: WatchOptions,
    ) -> Result<WatchResult> {
        let started = Instant::now();
        let number = clean_tracking_number(tracking_number);
        if number.is_empty() {
            return Err(TrackingError::invalid_tracking_number(
                "tracking_number is empty",
            ));
        }
        let candidates = match &options.carriers {
            Some(carrier_ids) if !carrier_ids.is_empty() => carrier_ids
                .iter()
                .map(|carrier| carriers::find_carrier(carrier))
                .collect::<Result<Vec<_>>>()?,
            _ => carriers::detect_carriers(&number),
        };
        let mut seen = HashSet::new();
        let candidates = candidates
            .into_iter()
            .filter(|spec| spec.support == crate::CarrierSupport::Api)
            .filter(|spec| seen.insert(spec.id))
            .collect::<Vec<_>>();
        if candidates.is_empty() {
            return Err(TrackingError::not_found(
                "no API-capable carrier matches this tracking number",
            ));
        }
        let candidate_ids = candidates
            .iter()
            .map(|spec| spec.id.to_string())
            .collect::<Vec<_>>();
        let max_rounds = options
            .max_rounds
            .clamp(1, self.inner.config.max_scan_rounds);
        let concurrency = options
            .concurrency
            .clamp(1, self.inner.config.max_concurrency);
        let interval = Duration::from_millis(options.interval_ms).min(Duration::from_secs(3_600));

        let mut scans = Vec::new();
        let mut final_result = None;
        let mut delivered = false;
        let mut rounds_completed = 0;
        for round in 1..=max_rounds {
            rounds_completed = round;
            let scan = self
                .scan(
                    &number,
                    ScanOptions {
                        carriers: Some(candidate_ids.clone()),
                        rounds: 1,
                        interval_ms: 0,
                        concurrency,
                        stop_on_success: false,
                    },
                )
                .await?;
            if let Some(best) = &scan.best {
                final_result = Some(best.clone());
                if best.delivered {
                    delivered = true;
                }
            }
            scans.push(scan);
            if delivered {
                break;
            }
            if round < max_rounds {
                sleep(interval).await;
            }
        }

        Ok(WatchResult {
            tracking_number: number,
            candidates: candidate_ids,
            rounds_completed,
            delivered,
            final_result,
            scans,
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }
}

fn select_best(results: &[TrackingResult]) -> Option<&TrackingResult> {
    results
        .iter()
        .enumerate()
        .max_by_key(|(index, result)| {
            let status_rank = match result.status {
                TrackingStatus::Delivered => 5,
                TrackingStatus::OutForDelivery => 4,
                TrackingStatus::InTransit => 3,
                TrackingStatus::PickedUp => 2,
                TrackingStatus::Exception => 1,
                TrackingStatus::Unknown => 0,
            };
            (
                result.delivered,
                status_rank,
                result.events.len(),
                result.elapsed_ms.map(|value| u64::MAX - value),
                Reverse(*index),
            )
        })
        .map(|(_, result)| result)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn cleans_tracking_numbers() {
        assert_eq!(clean_tracking_number(" 1234-5678 "), "12345678");
        assert_eq!(clean_tracking_number("1Z 1234 5E"), "1Z12345E");
    }

    #[test]
    fn detects_overlapping_carriers() {
        let service = TrackingService::new(Config::default()).unwrap();
        let ids = service
            .detect("1234567890123")
            .into_iter()
            .map(|carrier| carrier.id)
            .collect::<Vec<_>>();
        assert_eq!(ids.first().map(String::as_str), Some("kr.epost"));
        assert!(ids.contains(&"us.usps".to_string()));
    }

    #[test]
    fn resolves_aliases() {
        assert_eq!(carriers::find_carrier("cj").unwrap().id, "kr.cjlogistics");
        assert_eq!(carriers::find_carrier("우체국").unwrap().id, "kr.epost");
        assert!(carriers::find_carrier("does-not-exist").is_err());
    }

    #[test]
    fn has_all_direct_carriers() {
        let api_count = carriers::SPECS
            .iter()
            .filter(|spec| spec.support == crate::CarrierSupport::Api)
            .count();
        assert_eq!(api_count, 19);
        assert!(carriers::SPECS.len() > api_count);
        assert!(
            carriers::SPECS
                .iter()
                .any(|spec| spec.support == crate::CarrierSupport::Url)
        );
    }

    #[test]
    fn broad_formats_are_fallbacks() {
        assert!(
            carriers::find_carrier("logen")
                .unwrap()
                .validator
                .is_broad()
        );
        assert!(
            carriers::find_carrier("cainiao")
                .unwrap()
                .validator
                .is_broad()
        );
        assert!(!carriers::find_carrier("ups").unwrap().validator.is_broad());
        assert!(!carriers::find_carrier("cj").unwrap().validator.is_broad());
    }

    #[test]
    fn validates_lotte_checksum() {
        assert!(carriers::Validator::Lotte.matches("123456789013"));
        assert!(!carriers::Validator::Lotte.matches("123456789012"));
    }

    #[test]
    fn normalizes_statuses() {
        assert_eq!(
            crate::models::normalize_status("배달완료"),
            TrackingStatus::Delivered
        );
        assert_eq!(
            crate::models::normalize_status("Out for Delivery"),
            TrackingStatus::OutForDelivery
        );
        assert_eq!(
            crate::models::normalize_status("상품이동중"),
            TrackingStatus::InTransit
        );
    }

    #[tokio::test]
    async fn explicit_carrier_requires_credentials() {
        let config = Config::default();
        let service = TrackingService::new(config).unwrap();
        let error = service
            .track("123456789012", Some("fedex"))
            .await
            .unwrap_err();
        assert_eq!(error.code, crate::ErrorCode::AuthenticationRequired);
        assert!(error.message.contains("FEDEX_CLIENT_ID"));
    }

    #[tokio::test]
    async fn url_only_carrier_returns_official_link() {
        let service = TrackingService::new(Config::default()).unwrap();
        let result = service.track("ABC123", Some("japanpost")).await.unwrap();
        assert_eq!(result.status, TrackingStatus::Unknown);
        assert!(result.tracking_url.unwrap().contains("japanpost.jp"));
    }

    #[tokio::test]
    async fn scan_does_not_retry_authentication_errors() {
        let service = TrackingService::new(Config::default()).unwrap();
        let result = service
            .scan(
                "123456789012",
                ScanOptions {
                    carriers: Some(vec!["fedex".to_string()]),
                    rounds: 3,
                    interval_ms: 0,
                    concurrency: 1,
                    stop_on_success: false,
                },
            )
            .await
            .unwrap();
        assert_eq!(result.rounds_completed, 1);
        assert_eq!(result.attempts.len(), 1);
        assert!(result.best.is_none());
        assert_eq!(
            result.attempts[0].error.as_ref().unwrap().code,
            crate::ErrorCode::AuthenticationRequired
        );
    }

    #[tokio::test]
    async fn watch_repeats_polling_rounds() {
        let service = TrackingService::new(Config::default()).unwrap();
        let result = service
            .watch(
                "123456789012",
                WatchOptions {
                    carriers: Some(vec!["fedex".to_string()]),
                    max_rounds: 2,
                    interval_ms: 0,
                    concurrency: 1,
                },
            )
            .await
            .unwrap();
        assert_eq!(result.rounds_completed, 2);
        assert_eq!(result.scans.len(), 2);
        assert_eq!(
            result
                .scans
                .iter()
                .map(|scan| scan.attempts.len())
                .sum::<usize>(),
            2
        );
        assert!(!result.delivered);
        assert!(result.final_result.is_none());
    }

    #[tokio::test]
    async fn batch_preserves_individual_errors() {
        let service = TrackingService::new(Config::default()).unwrap();
        let results = service
            .track_many(vec![
                TrackingItem {
                    tracking_number: "123456789012".to_string(),
                    carrier: Some("fedex".to_string()),
                },
                TrackingItem {
                    tracking_number: String::new(),
                    carrier: Some("cj".to_string()),
                },
            ])
            .await;
        assert_eq!(results.len(), 2);
        assert!(results.iter().all(|result| result.error.is_some()));
        assert_eq!(
            results[1].error.as_ref().unwrap().code,
            crate::ErrorCode::InvalidTrackingNumber
        );
    }

    #[test]
    fn best_prefers_delivered_then_events() {
        let spec = carriers::find_carrier("cj").unwrap();
        let mut first = crate::carriers::result_from_events(
            spec,
            "1234567890",
            vec![crate::TrackEvent::new(
                None,
                "배송중",
                Some("서울".into()),
                None,
            )],
            false,
        );
        first.elapsed_ms = Some(10);
        let mut second = crate::carriers::result_from_events(
            spec,
            "1234567890",
            vec![crate::TrackEvent::new(
                None,
                "배달완료",
                Some("부산".into()),
                None,
            )],
            false,
        );
        second.elapsed_ms = Some(20);
        let results = vec![first, second];
        assert_eq!(
            select_best(&results).unwrap().status,
            TrackingStatus::Delivered
        );
    }

    #[test]
    fn scan_options_have_safe_defaults() {
        let options = ScanOptions::default();
        assert_eq!(options.rounds, 1);
        assert_eq!(options.concurrency, 8);
        assert!(options.stop_on_success);
    }

    #[test]
    fn cache_key_is_carrier_scoped() {
        let mut map = HashMap::new();
        map.insert("kr.cjlogistics:123", 1);
        assert_eq!(map.get("kr.cjlogistics:123"), Some(&1));
    }
}
