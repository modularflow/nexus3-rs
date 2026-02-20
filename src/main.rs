//! NEXUS3 CLI entry point.
//!
//! Default: REPL mode. --serve for headless server, --connect for client mode.

use clap::Parser;
use nexus3::cli::Args;
use nexus3::config::loader::load_config;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();

    // Initialize tracing
    let level = if args.verbose { "debug" } else { "warn" };
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(level)),
        )
        .with_target(false)
        .init();

    // Load config
    let cwd = std::env::current_dir()?;
    let config = load_config(None, Some(&cwd))
        .unwrap_or_else(|e| {
            tracing::warn!("Config load error (using defaults): {e}");
            nexus3::config::schema::Config::default()
        });

    // Dispatch based on args
    if args.serve {
        let port = args.port.unwrap_or(config.server.port);
        return nexus3::cli::serve::run_serve(config, port).await;
    }

    if args.connect {
        eprintln!("nexus3-rs: --connect not yet implemented");
        return Ok(());
    }

    if let Some(ref subcmd) = args.subcommand {
        match subcmd {
            nexus3::cli::Subcommand::InitGlobal { force } => {
                let (success, message) = nexus3::cli::init::init_global(*force);
                if success {
                    eprintln!("{message}");
                } else {
                    eprintln!("Error: {message}");
                    std::process::exit(1);
                }
                return Ok(());
            }
            nexus3::cli::Subcommand::Rpc { .. } => {
                eprintln!("nexus3-rs: rpc subcommands not yet implemented");
                return Ok(());
            }
        }
    }

    // Default: REPL mode
    let startup = nexus3::cli::repl::StartupMode::from_args(
        args.fresh,
        args.resume,
        args.session.as_deref(),
    );
    nexus3::cli::repl::run_repl(config, args.model.as_deref(), startup).await
}
