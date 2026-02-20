//! CLI — argument parsing, REPL, serve mode.

use clap::Parser;

pub mod init;
pub mod repl;
pub mod serve;

/// NEXUS3 CLI arguments.
#[derive(Parser, Debug)]
#[command(name = "nexus3")]
#[command(about = "AI-powered CLI agent framework")]
pub struct Args {
    /// Start fresh temp session (skip lobby)
    #[arg(long)]
    pub fresh: bool,

    /// Resume last session
    #[arg(long)]
    pub resume: bool,

    /// Load named session
    #[arg(short, long)]
    pub session: Option<String>,

    /// Custom system prompt file (with --fresh)
    #[arg(long)]
    pub template: Option<String>,

    /// Model alias or ID
    #[arg(short, long)]
    pub model: Option<String>,

    /// Run headless HTTP server (requires NEXUS_DEV=1)
    #[arg(long)]
    pub serve: bool,

    /// Server port (with --serve)
    #[arg(long, default_value = "8765")]
    pub port: Option<u16>,

    /// Connect to existing server
    #[arg(long)]
    pub connect: bool,

    /// Agent ID (with --connect)
    #[arg(short, long)]
    pub agent: Option<String>,

    /// Scan ports for servers (e.g. "9000" or "8765,9000-9050")
    #[arg(long)]
    pub scan: Option<String>,

    /// Explicit API key
    #[arg(long)]
    pub api_key: Option<String>,

    /// Verbose output
    #[arg(short, long)]
    pub verbose: bool,

    /// Subcommand (e.g. rpc, init-global)
    #[command(subcommand)]
    pub subcommand: Option<Subcommand>,
}

#[derive(clap::Subcommand, Debug)]
pub enum Subcommand {
    /// RPC commands (detect, list, create, destroy, send, status, compact, cancel, shutdown)
    Rpc {
        #[command(subcommand)]
        cmd: Option<RpcCommand>,
    },
    /// Initialize global config
    #[command(name = "init-global")]
    InitGlobal {
        #[arg(long)]
        force: bool,
    },
}

#[derive(clap::Subcommand, Debug)]
pub enum RpcCommand {
    Detect,
    List,
    Create { name: String },
    Destroy { name: String },
    Send { name: String, message: String },
    Status { name: Option<String> },
    Compact { name: String },
    Cancel { name: String, request_id: String },
    Shutdown,
}
