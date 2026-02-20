# NEXUS3 (Rust)

A Rust rewrite of [NEXUS3](https://github.com/Incurian/NEXUS3), a secure, multi-agent CLI framework for AI-powered software engineering.

**Status:** Core implementation complete. Interactive REPL, multi-provider LLM support, built-in skills, JSON-RPC server, MCP client, session persistence.

## Quick Start

```bash
# Build
cargo build --release

# Run the REPL (requires OPENROUTER_API_KEY or configured provider)
cargo run

# Start headless server (requires NEXUS_DEV=1)
NEXUS_DEV=1 cargo run -- --serve 9000
```

## Features

- **Interactive REPL** with reedline (history, vi/emacs modes)
- **Multi-provider LLM support** — OpenRouter, OpenAI, Anthropic, Azure, Ollama, vLLM
- **Streaming responses** with colored terminal output
- **30+ built-in skills** — file operations, search, git, shell, code outline, inter-agent RPC
- **Permission system** — yolo/trusted/sandboxed presets with per-tool control
- **JSON-RPC 2.0 server** — multi-agent management via HTTP API
- **MCP client** — connect to Model Context Protocol servers, expose tools as skills
- **Session persistence** — save/load/resume, compatible with Python NEXUS3 sessions
- **Security** — SSRF protection, path validation, secret redaction, token auth

## Architecture

```
nexus3-rs/src/
├── main.rs          # CLI entry (clap args → REPL or serve)
├── lib.rs           # Library root
├── core/            # Types, interfaces, errors, permissions, validation
├── config/          # Pydantic-equivalent schema, layered config loader
├── provider/        # LLM providers (OpenAI-compat, retry logic, SSRF protection)
├── context/         # System prompt builder, token counting, git context
├── session/         # Session coordinator (turn loop), tool dispatch, persistence
├── skill/           # Skill trait, registry, 30+ built-in skills
│   └── builtin/     # file_ops, search, exec, git, structured, nexus RPC
├── rpc/             # JSON-RPC protocol, HTTP server (axum), agent pool, auth
├── display/         # Terminal output (crossterm themes, streaming display)
├── cli/             # REPL (reedline), serve mode, arg parser
├── mcp/             # MCP protocol, stdio transport, client, skill adapter, registry
├── patch/           # Unified diff parsing/application
├── clipboard/       # Scoped clipboard (agent/project/system)
├── defaults/        # Bundled config and system prompts
└── client.rs        # NexusClient HTTP client for agent communication
```

## Build & Test

```bash
cargo build              # Debug build
cargo build --release    # Release build (8.6MB stripped binary)
cargo test               # Run all tests (170+)
cargo doc --open         # API documentation
```

## Spec & Plan

- **[NEXUS3-RUST-SPEC.md](../docs/plans/NEXUS3-RUST-SPEC.md)** — Functional specification
- **[NEXUS3-RUST-PLAN.md](../docs/plans/NEXUS3-RUST-PLAN.md)** — Phased implementation plan
- **[NEXUS3-RUST-REFERENCE.md](../docs/NEXUS3-RUST-REFERENCE.md)** — Python→Rust mapping reference

## CLI Usage

```bash
nexus3                          # Interactive REPL
nexus3 --model haiku            # Use specific model
nexus3 --serve 9000             # Headless server (requires NEXUS_DEV=1)
nexus3 --verbose                # Debug output
```

### REPL Commands

| Command | Description |
|---------|-------------|
| `/status` | Token usage and message count |
| `/model` | Show current model |
| `/tools` | List registered tools |
| `/cwd` | Show working directory |
| `/clear` | Clear terminal |
| `/help` | Show help |
| `/quit` | Exit |

## Configuration

Compatible with Python NEXUS3 config format. Looks for:
- `~/.nexus3/config.json` (global)
- `.nexus3/config.json` (local, overrides global)

```json
{
  "default_model": "sonnet",
  "providers": {
    "openrouter": {
      "type": "openrouter",
      "api_key_env": "OPENROUTER_API_KEY"
    }
  },
  "models": {
    "sonnet": { "id": "anthropic/claude-sonnet-4", "context_window": 200000 }
  }
}
```

## License

MIT
