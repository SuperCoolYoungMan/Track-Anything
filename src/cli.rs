//! Command-line interface for humans and automation.

use std::io::{self, Read};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};
use serde::Serialize;
use serde_json::{Value, json};

use crate::models::{Carrier, ScanOptions, TrackingItem, TrackingResult, WatchOptions};
use crate::service::TrackingService;
use crate::{TrackingError, mcp};

#[derive(Debug, Parser)]
#[command(
    name = "track-anything",
    version,
    about = "Fast, carrier-direct parcel tracking for humans and agents"
)]
pub struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Track one parcel. Without --carrier, format-specific carriers race first.
    Track(TrackArgs),
    /// Scan every format-matching carrier concurrently.
    Scan(ScanArgs),
    /// Poll every candidate until delivery or the round budget is exhausted.
    Watch(WatchArgs),
    /// Track a JSON array of parcels from a file or stdin.
    TrackMany(TrackManyArgs),
    /// List supported carriers.
    Carriers(CarriersArgs),
    /// Detect candidate carriers without network access.
    Detect(DetectArgs),
    /// Print the official tracking-page URL.
    Url(UrlArgs),
    /// Run the MCP server.
    Mcp(McpArgs),
}

#[derive(Debug, Args)]
struct TrackArgs {
    tracking_number: String,
    #[arg(long, help = "Carrier id or alias, for example cj or kr.cjlogistics")]
    carrier: Option<String>,
    #[arg(long, help = "Emit machine-readable JSON")]
    json: bool,
    #[arg(long, help = "Include the raw carrier payload in JSON output")]
    include_raw: bool,
}

#[derive(Debug, Args)]
struct ScanArgs {
    tracking_number: String,
    #[arg(long = "carrier", help = "Restrict scan to a carrier; repeatable")]
    carriers: Vec<String>,
    #[arg(
        long,
        default_value_t = 1,
        help = "Retry rounds for retryable failures"
    )]
    rounds: u32,
    #[arg(long, default_value_t = 500, help = "Base delay between rounds")]
    interval_ms: u64,
    #[arg(long, default_value_t = 8, help = "Maximum concurrent carriers")]
    concurrency: usize,
    #[arg(long, help = "Continue scanning all rounds even after a success")]
    no_stop_on_success: bool,
    #[arg(long, help = "Include full event histories on every attempt")]
    verbose: bool,
    #[arg(long, help = "Emit machine-readable JSON")]
    json: bool,
}

#[derive(Debug, Args)]
struct WatchArgs {
    tracking_number: String,
    #[arg(long = "carrier", help = "Restrict watch to a carrier; repeatable")]
    carriers: Vec<String>,
    #[arg(long, default_value_t = 5, help = "Maximum polling rounds")]
    max_rounds: u32,
    #[arg(long, default_value_t = 30_000, help = "Delay between polling rounds")]
    interval_ms: u64,
    #[arg(
        long,
        default_value_t = 8,
        help = "Maximum concurrent carriers per round"
    )]
    concurrency: usize,
    #[arg(long, help = "Total watch time budget in milliseconds")]
    max_total_ms: Option<u64>,
    #[arg(long, help = "Include full event histories on every per-round attempt")]
    verbose: bool,
    #[arg(long, help = "Emit machine-readable JSON")]
    json: bool,
}

#[derive(Debug, Args)]
struct TrackManyArgs {
    #[arg(default_value = "-", help = "JSON file path, or - for stdin")]
    input: PathBuf,
    #[arg(long, help = "Emit machine-readable JSON")]
    json: bool,
}

#[derive(Debug, Args)]
struct CarriersArgs {
    #[arg(long, help = "Filter by ISO country code")]
    country: Option<String>,
    #[arg(long, help = "Filter by support level")]
    support: Option<String>,
    #[arg(long, help = "Emit machine-readable JSON")]
    json: bool,
}

#[derive(Debug, Args)]
struct DetectArgs {
    tracking_number: String,
    #[arg(long, help = "Emit machine-readable JSON")]
    json: bool,
}

#[derive(Debug, Args)]
struct UrlArgs {
    tracking_number: String,
    #[arg(long)]
    carrier: String,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum McpTransport {
    Stdio,
    Http,
}

#[derive(Debug, Args)]
pub struct McpArgs {
    #[arg(long, value_enum, default_value_t = McpTransport::Stdio)]
    pub transport: McpTransport,
    #[arg(
        long,
        default_value = "127.0.0.1:8000",
        env = "TRACK_ANYTHING_HTTP_BIND"
    )]
    pub bind: String,
    #[arg(
        long,
        env = "TRACK_ANYTHING_HTTP_INSECURE",
        help = "Allow non-loopback HTTP bind without a bearer token"
    )]
    pub insecure: bool,
}

#[derive(Debug, Parser)]
#[command(
    name = "track-anything-mcp",
    version,
    about = "Track Anything MCP server"
)]
struct McpCli {
    #[command(flatten)]
    args: McpArgs,
}

pub fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(io::stderr)
        .with_ansi(false)
        .try_init();
}

fn print_json<T: Serialize>(value: &T) {
    match serde_json::to_string_pretty(value) {
        Ok(json) => println!("{json}"),
        Err(error) => eprintln!("error: failed to serialize output: {error}"),
    }
}

fn print_error(error: &TrackingError, json_output: bool) {
    if json_output {
        eprintln!(
            "{}",
            serde_json::to_string_pretty(&json!({ "error": error }))
                .unwrap_or_else(|_| "{\"error\":\"serialization failed\"}".to_string())
        );
    } else {
        eprintln!("error: {error}");
    }
}

fn print_carriers(carriers: &[Carrier]) {
    for carrier in carriers {
        println!(
            "{}\t{}\t{}\t{}",
            carrier.id,
            carrier.name,
            carrier.country.as_deref().unwrap_or("-"),
            carrier.support.as_str()
        );
    }
}

fn print_tracking_result(result: &TrackingResult) {
    println!("Carrier: {} ({})", result.carrier_name, result.carrier_id);
    println!("Status: {}", result.status);
    if let Some(url) = &result.tracking_url {
        println!("URL: {url}");
    }
    if let Some(elapsed_ms) = result.elapsed_ms {
        println!(
            "Elapsed: {elapsed_ms} ms{}",
            if result.cached { " (cached)" } else { "" }
        );
    }
    if result.events.is_empty() {
        println!("(no events)");
    }
    for event in &result.events {
        let mut line = format!(
            "{}  {}{}",
            event.time.as_deref().unwrap_or("-"),
            event.status,
            event
                .location
                .as_ref()
                .map(|location| format!("  @ {location}"))
                .unwrap_or_default()
        );
        if let Some(detail) = &event.detail
            && detail != &event.status
        {
            line.push_str(&format!("  — {detail}"));
        }
        println!("{line}");
    }
}

fn read_batch(path: &PathBuf) -> anyhow::Result<Vec<TrackingItem>> {
    let mut input = String::new();
    if path.as_os_str() == "-" {
        io::stdin().read_to_string(&mut input)?;
    } else {
        input = std::fs::read_to_string(path)?;
    }
    let value: Value = serde_json::from_str(&input)?;
    let values = if let Some(items) = value.as_array() {
        items.clone()
    } else if let Some(items) = value.get("items").and_then(Value::as_array) {
        items.clone()
    } else {
        return Err(anyhow::anyhow!(
            "batch input must be a JSON array or an object with an items array"
        ));
    };
    values
        .into_iter()
        .map(|value| {
            if let Some(number) = value.as_str() {
                Ok(TrackingItem {
                    tracking_number: number.to_string(),
                    carrier: None,
                })
            } else {
                serde_json::from_value(value).map_err(anyhow::Error::from)
            }
        })
        .collect()
}

pub async fn run() -> anyhow::Result<ExitCode> {
    let cli = Cli::parse();
    match cli.command {
        Command::Mcp(args) => {
            run_mcp(args).await?;
            Ok(ExitCode::SUCCESS)
        }
        command => {
            let service = TrackingService::from_env()?;
            match command {
                Command::Track(args) => {
                    match service
                        .track(&args.tracking_number, args.carrier.as_deref())
                        .await
                    {
                        Ok(result) if args.json => {
                            print_json(&result.to_json_value(args.include_raw));
                            Ok(ExitCode::SUCCESS)
                        }
                        Ok(result) => {
                            print_tracking_result(&result);
                            Ok(ExitCode::SUCCESS)
                        }
                        Err(error) => {
                            print_error(&error, args.json);
                            Ok(ExitCode::from(2))
                        }
                    }
                }
                Command::Scan(args) => {
                    let result = service
                        .scan(
                            &args.tracking_number,
                            ScanOptions {
                                carriers: (!args.carriers.is_empty()).then_some(args.carriers),
                                rounds: args.rounds,
                                interval_ms: args.interval_ms,
                                concurrency: args.concurrency,
                                stop_on_success: !args.no_stop_on_success,
                                verbose: args.verbose || !args.json,
                            },
                        )
                        .await;
                    match result {
                        Ok(result) if args.json => {
                            print_json(&result);
                            Ok(if result.succeeded() {
                                ExitCode::SUCCESS
                            } else {
                                ExitCode::from(2)
                            })
                        }
                        Ok(result) => {
                            println!("Tracking number: {}", result.tracking_number);
                            println!("Candidates: {}", result.candidates.join(", "));
                            println!(
                                "Rounds: {}  Elapsed: {} ms",
                                result.rounds_completed, result.elapsed_ms
                            );
                            for attempt in &result.attempts {
                                match (&attempt.status, &attempt.event_count, &attempt.error) {
                                    (Some(status), Some(count), _) => println!(
                                        "[round {}] {} OK {} ({} events, {} ms)",
                                        attempt.round,
                                        attempt.carrier_id,
                                        status,
                                        count,
                                        attempt.elapsed_ms
                                    ),
                                    (_, _, Some(error)) => println!(
                                        "[round {}] {} ERROR {} ({} ms)",
                                        attempt.round,
                                        attempt.carrier_id,
                                        error,
                                        attempt.elapsed_ms
                                    ),
                                    _ => println!(
                                        "[round {}] {} UNKNOWN ({} ms)",
                                        attempt.round, attempt.carrier_id, attempt.elapsed_ms
                                    ),
                                }
                            }
                            if let Some(best) = &result.best {
                                println!("\nBest result:");
                                print_tracking_result(best);
                            }
                            Ok(if result.succeeded() {
                                ExitCode::SUCCESS
                            } else {
                                ExitCode::from(2)
                            })
                        }
                        Err(error) => {
                            print_error(&error, args.json);
                            Ok(ExitCode::from(2))
                        }
                    }
                }
                Command::Watch(args) => {
                    let result = service
                        .watch(
                            &args.tracking_number,
                            WatchOptions {
                                carriers: (!args.carriers.is_empty()).then_some(args.carriers),
                                max_rounds: args.max_rounds,
                                interval_ms: args.interval_ms,
                                concurrency: args.concurrency,
                                max_total_ms: args.max_total_ms,
                                verbose: args.verbose,
                            },
                        )
                        .await;
                    match result {
                        Ok(result) if args.json => {
                            print_json(&result);
                            Ok(if result.final_result.is_some() {
                                ExitCode::SUCCESS
                            } else {
                                ExitCode::from(2)
                            })
                        }
                        Ok(result) => {
                            println!("Tracking number: {}", result.tracking_number);
                            println!(
                                "Rounds: {}  Delivered: {}  Timed out: {}  Elapsed: {} ms",
                                result.rounds_completed,
                                result.delivered,
                                result.timed_out,
                                result.elapsed_ms
                            );
                            for scan in &result.scans {
                                println!(
                                    "[round {}] {} successful attempt(s)",
                                    scan.rounds_completed,
                                    scan.attempts
                                        .iter()
                                        .filter(|attempt| attempt.status.is_some())
                                        .count()
                                );
                            }
                            if let Some(final_result) = &result.final_result {
                                println!("\nLatest result:");
                                print_tracking_result(final_result);
                            }
                            Ok(if result.final_result.is_some() {
                                ExitCode::SUCCESS
                            } else {
                                ExitCode::from(2)
                            })
                        }
                        Err(error) => {
                            print_error(&error, args.json);
                            Ok(ExitCode::from(2))
                        }
                    }
                }
                Command::TrackMany(args) => {
                    let items = read_batch(&args.input)?;
                    let results = match service.try_track_many(items).await {
                        Ok(results) => results,
                        Err(error) => {
                            print_error(&error, args.json);
                            return Ok(ExitCode::from(2));
                        }
                    };
                    let succeeded = results
                        .iter()
                        .filter(|result| result.result.is_some())
                        .count();
                    if args.json {
                        print_json(&json!({
                            "count": results.len(),
                            "succeeded": succeeded,
                            "failed": results.len().saturating_sub(succeeded),
                            "results": results,
                        }));
                    } else {
                        for result in &results {
                            match &result.result {
                                Some(tracking) => println!(
                                    "{}\t{}\t{}\t{} events",
                                    result.tracking_number,
                                    tracking.carrier_id,
                                    tracking.status,
                                    tracking.events.len()
                                ),
                                None => println!(
                                    "{}\tERROR\t{}",
                                    result.tracking_number,
                                    result
                                        .error
                                        .as_ref()
                                        .map(ToString::to_string)
                                        .unwrap_or_else(|| "unknown error".to_string())
                                ),
                            }
                        }
                    }
                    Ok(if succeeded > 0 {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::from(2)
                    })
                }
                Command::Carriers(args) => {
                    let country = args.country.map(|value| value.to_uppercase());
                    let carriers = service
                        .list_carriers()
                        .into_iter()
                        .filter(|carrier| {
                            country
                                .as_ref()
                                .is_none_or(|country| carrier.country.as_deref() == Some(country))
                        })
                        .filter(|carrier| {
                            args.support
                                .as_ref()
                                .is_none_or(|support| carrier.support.as_str() == support)
                        })
                        .collect::<Vec<_>>();
                    if args.json {
                        print_json(&carriers);
                    } else {
                        print_carriers(&carriers);
                    }
                    Ok(ExitCode::SUCCESS)
                }
                Command::Detect(args) => {
                    let carriers = service.detect(&args.tracking_number);
                    if args.json {
                        print_json(&carriers);
                    } else if carriers.is_empty() {
                        println!("no carrier detected");
                    } else {
                        print_carriers(&carriers);
                    }
                    Ok(ExitCode::SUCCESS)
                }
                Command::Url(args) => {
                    match service.tracking_url(&args.tracking_number, &args.carrier) {
                        Ok(Some(url)) => {
                            println!("{url}");
                            Ok(ExitCode::SUCCESS)
                        }
                        Ok(None) => {
                            eprintln!("error: carrier has no registered tracking URL");
                            Ok(ExitCode::from(2))
                        }
                        Err(error) => {
                            print_error(&error, false);
                            Ok(ExitCode::from(2))
                        }
                    }
                }
                Command::Mcp(_) => unreachable!(),
            }
        }
    }
}

pub async fn run_mcp(args: McpArgs) -> anyhow::Result<()> {
    let service = TrackingService::from_env()?;
    match args.transport {
        McpTransport::Stdio => mcp::serve_stdio(service).await,
        McpTransport::Http => {
            mcp::serve_http_with_options(
                service,
                mcp::HttpServerOptions::from_env(args.bind, args.insecure),
            )
            .await
        }
    }
}

pub async fn run_standalone_mcp() -> anyhow::Result<()> {
    let cli = McpCli::parse();
    run_mcp(cli.args).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_track_command() {
        let cli = Cli::try_parse_from([
            "track-anything",
            "track",
            "1234567890",
            "--carrier",
            "cj",
            "--json",
        ])
        .unwrap();
        assert!(matches!(cli.command, Command::Track(_)));
    }

    #[test]
    fn parses_scan_rounds() {
        let cli = Cli::try_parse_from([
            "track-anything",
            "scan",
            "1234567890",
            "--rounds",
            "3",
            "--carrier",
            "cj",
            "--carrier",
            "hanjin",
        ])
        .unwrap();
        match cli.command {
            Command::Scan(args) => {
                assert_eq!(args.rounds, 3);
                assert_eq!(args.carriers.len(), 2);
            }
            _ => panic!("expected scan command"),
        }
    }

    #[test]
    fn parses_watch_command() {
        let cli = Cli::try_parse_from([
            "track-anything",
            "watch",
            "1234567890",
            "--max-rounds",
            "4",
            "--interval-ms",
            "1000",
            "--max-total-ms",
            "5000",
            "--carrier",
            "cj",
        ])
        .unwrap();
        match cli.command {
            Command::Watch(args) => {
                assert_eq!(args.max_rounds, 4);
                assert_eq!(args.interval_ms, 1000);
                assert_eq!(args.max_total_ms, Some(5000));
                assert_eq!(args.carriers, vec!["cj"]);
            }
            _ => panic!("expected watch command"),
        }
    }

    #[test]
    fn parses_mcp_http() {
        let cli = McpCli::try_parse_from([
            "track-anything-mcp",
            "--transport",
            "http",
            "--bind",
            "0.0.0.0:9000",
            "--insecure",
        ])
        .unwrap();
        assert!(matches!(cli.args.transport, McpTransport::Http));
        assert_eq!(cli.args.bind, "0.0.0.0:9000");
        assert!(cli.args.insecure);
    }
}
