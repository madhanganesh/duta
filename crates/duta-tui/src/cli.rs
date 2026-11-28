//! Command-line arguments.

use std::path::PathBuf;

use clap::Parser;

/// duta: a fast, keyboard-driven terminal API client.
#[derive(Debug, Clone, Default, Parser)]
#[command(name = "duta", version, about)]
pub struct Cli {
    /// Workspace directory (default: ./.duta, then the user config directory).
    #[arg(long, value_name = "PATH")]
    pub dir: Option<PathBuf>,

    /// Project to open on start.
    #[arg(long, value_name = "NAME")]
    pub project: Option<String>,

    /// Environment to select on start.
    #[arg(long, value_name = "NAME")]
    pub env: Option<String>,
}
