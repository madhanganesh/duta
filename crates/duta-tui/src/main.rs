use clap::Parser;
use duta_tui::{app, cli::Cli, logging, startup, terminal};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let _log_guard = logging::init();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), ?cli, "starting duta");

    // Load the workspace before taking over the terminal, so that errors print plainly.
    let state = startup::initial_state(&cli)?;
    let term = terminal::init()?;
    let result = app::run(term, state).await;
    terminal::restore();

    if let Err(e) = &result {
        tracing::error!("exiting with error: {e:#}");
    }
    result
}
