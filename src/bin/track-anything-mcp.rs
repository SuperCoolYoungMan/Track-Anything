use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    track_anything::cli::init_tracing();
    match track_anything::cli::run_standalone_mcp().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
