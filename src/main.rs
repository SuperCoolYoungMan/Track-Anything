use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    track_anything::cli::init_tracing();
    match track_anything::cli::run().await {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
