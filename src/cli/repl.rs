//! REPL — interactive input loop with reedline.
//!
//! Supports session persistence: --fresh, --resume, --session NAME.
//! Default: shows lobby with session picker.

use std::sync::Arc;

use chrono::Utc;
use reedline::{DefaultPrompt, DefaultPromptSegment, Reedline, Signal};
use tokio::sync::Mutex;

use crate::config::schema::Config;
use crate::context::manager::ContextManager;
use crate::core::permissions::PermissionLevel;
use crate::core::policy::{ConfirmationResult, PermissionPolicy};
use crate::core::types::{Message, Role, ToolResult};
use crate::display::streaming::StreamingDisplay;
use crate::provider::ProviderRegistry;
use crate::session::persistence::SavedSession;
use crate::session::session::{ConfirmCallback, Session, SessionCallback};
use crate::session::storage::SessionManager;
use crate::session::ToolDispatcher;
use crate::skill::builtin;
use crate::skill::{DefaultServiceContainer, ServiceContainer, SkillRegistry};

/// SessionCallback that prints to terminal via StreamingDisplay.
struct DisplaySessionCallback {
    display: StreamingDisplay,
}

impl DisplaySessionCallback {
    fn new() -> Self {
        Self {
            display: StreamingDisplay::new(),
        }
    }
}

impl SessionCallback for DisplaySessionCallback {
    fn on_content(&self, text: &str) {
        self.display.print_content(text);
    }

    fn on_reasoning(&self, text: &str) {
        self.display.print_reasoning(text);
    }

    fn on_tool_started(&self, name: &str) {
        self.display.print_tool_started(name);
    }

    fn on_tool_complete(&self, name: &str, result: &ToolResult) {
        self.display.print_tool_complete(name, result);
    }

    fn on_stream_complete(&self) {
        self.display.finish_response();
    }
}

/// How the REPL session starts.
pub enum StartupMode {
    Lobby,
    Fresh,
    Resume,
    Named(String),
}

impl StartupMode {
    pub fn from_args(fresh: bool, resume: bool, session: Option<&str>) -> Self {
        if fresh {
            Self::Fresh
        } else if resume {
            Self::Resume
        } else if let Some(name) = session {
            Self::Named(name.to_string())
        } else {
            Self::Lobby
        }
    }
}

/// Terminal-based confirmation callback for TRUSTED mode.
struct TerminalConfirmCallback;

#[async_trait::async_trait]
impl ConfirmCallback for TerminalConfirmCallback {
    async fn confirm(
        &self,
        tool_name: &str,
        args: &serde_json::Value,
        path_hint: Option<&str>,
    ) -> ConfirmationResult {
        let target = path_hint.unwrap_or("(no path)");
        eprintln!();
        eprintln!("  Permission required: {tool_name}");
        eprintln!("  Target: {target}");

        if let Some(cmd) = args.get("command").and_then(|v| v.as_str()) {
            let display_cmd = if cmd.len() > 80 { &cmd[..80] } else { cmd };
            eprintln!("  Command: {display_cmd}");
        }

        eprintln!();
        eprintln!("  [y] Allow once  [n] Deny  [a] Allow all in CWD");
        eprint!("  > ");
        let _ = std::io::Write::flush(&mut std::io::stderr());

        // Read one line from stdin (blocking, but brief)
        let response = tokio::task::spawn_blocking(|| {
            let mut input = String::new();
            std::io::stdin().read_line(&mut input).ok();
            input.trim().to_lowercase()
        })
        .await
        .unwrap_or_default();

        match response.as_str() {
            "y" | "yes" => ConfirmationResult::AllowOnce,
            "a" | "all" => ConfirmationResult::AllowExecCwd,
            _ => ConfirmationResult::Deny,
        }
    }
}

/// Mutable REPL state accessible from command handlers.
struct ReplState {
    config: Config,
    registry: ProviderRegistry,
    current_model_alias: String,
    current_model_id: String,
    session_name: Option<String>,
    session_manager: SessionManager,
}

/// Snapshot the live session into a SavedSession for persistence.
fn snapshot_session(
    session: &Session,
    state: &ReplState,
    cwd: &std::path::Path,
) -> SavedSession {
    let messages: Vec<serde_json::Value> = session
        .context
        .messages
        .iter()
        .filter_map(|m| serde_json::to_value(m).ok())
        .collect();

    let agent_id = state
        .session_name
        .clone()
        .unwrap_or_else(|| "main".into());

    SavedSession {
        schema_version: 1,
        agent_id,
        created_at: Utc::now(),
        modified_at: Utc::now(),
        messages,
        system_prompt: String::new(),
        system_prompt_path: None,
        working_directory: cwd.display().to_string(),
        permission_level: "trusted".into(),
        permission_preset: Some("trusted".into()),
        disabled_tools: Vec::new(),
        session_allowances: serde_json::json!({}),
        model_alias: Some(state.current_model_alias.clone()),
        token_usage: serde_json::json!({}),
        provenance: "user".into(),
    }
}

/// Restore messages from a SavedSession into the live context.
fn restore_messages(context: &mut ContextManager, saved: &SavedSession) {
    for msg_val in &saved.messages {
        if let Ok(msg) = serde_json::from_value::<Message>(msg_val.clone()) {
            context.append(msg);
        }
    }
}

/// Show the lobby and return the chosen startup action.
fn show_lobby(display: &StreamingDisplay, sm: &SessionManager) -> StartupMode {
    let has_last = sm.load_last_session().is_ok();
    let saved = sm.list_sessions();

    display.print_info("nexus3 session lobby");
    display.print_info("─────────────────────");

    let mut options = Vec::new();

    if has_last {
        options.push("resume");
        display.print_info("  [r] Resume last session");
    }
    options.push("fresh");
    display.print_info("  [n] New session");

    if !saved.is_empty() {
        display.print_info(&format!("  [s] Saved sessions ({})", saved.len()));
        for name in &saved {
            display.print_info(&format!("       - {name}"));
        }
    }
    display.print_info("");

    let mut line_editor = Reedline::create();
    let prompt = DefaultPrompt::new(
        DefaultPromptSegment::Basic("choice> ".into()),
        DefaultPromptSegment::Empty,
    );

    loop {
        match line_editor.read_line(&prompt) {
            Ok(Signal::Success(line)) => {
                let input = line.trim().to_lowercase();
                match input.as_str() {
                    "r" | "resume" if has_last => return StartupMode::Resume,
                    "n" | "new" | "fresh" => return StartupMode::Fresh,
                    _ if !saved.is_empty() && saved.contains(&input) => {
                        return StartupMode::Named(input);
                    }
                    _ => {
                        display.print_error("Invalid choice. Try again.");
                    }
                }
            }
            Ok(Signal::CtrlC) | Ok(Signal::CtrlD) => {
                return StartupMode::Fresh;
            }
            Err(_) => return StartupMode::Fresh,
        }
    }
}

/// Run the interactive REPL.
pub async fn run_repl(
    config: Config,
    model_alias: Option<&str>,
    startup: StartupMode,
) -> anyhow::Result<()> {
    let cwd = std::env::current_dir()?;
    let display = StreamingDisplay::new();

    let sm = SessionManager::new(
        SessionManager::default_path().unwrap_or_else(|| cwd.join(".nexus3").join("sessions")),
    );

    // Resolve startup mode (lobby may override)
    let startup = match startup {
        StartupMode::Lobby => show_lobby(&display, &sm),
        other => other,
    };

    // Load saved session if resuming
    let saved_session: Option<SavedSession> = match &startup {
        StartupMode::Resume => match sm.load_last_session() {
            Ok(s) => Some(s),
            Err(e) => {
                display.print_error(&format!("No last session to resume: {e}"));
                None
            }
        },
        StartupMode::Named(name) => match sm.load_session(name) {
            Ok(s) => Some(s),
            Err(e) => {
                display.print_error(&format!("Cannot load session '{name}': {e}"));
                None
            }
        },
        _ => None,
    };

    // Determine model: saved session's model or CLI arg or default
    let effective_model = saved_session
        .as_ref()
        .and_then(|s| s.model_alias.as_deref())
        .or(model_alias);

    // Resolve provider + model
    let mut registry = ProviderRegistry::new(config.clone());
    let provider = registry
        .get_for_model(effective_model)
        .map_err(|e| anyhow::anyhow!("{}", e))?;

    let resolved = config
        .resolve_model(effective_model)
        .map_err(|e| anyhow::anyhow!("{}", e))?;

    // Build context
    let mut context = ContextManager::from_config(
        &cwd,
        &config.context,
        resolved.context_window,
        true,
    );

    // Restore messages from saved session
    if let Some(ref saved) = saved_session {
        restore_messages(&mut context, saved);
    }

    // Build skill registry
    let services: Arc<dyn ServiceContainer> = Arc::new(DefaultServiceContainer::new(
        cwd.clone(),
        PermissionLevel::Trusted,
        config.skill_timeout,
    ));
    let mut skill_registry = SkillRegistry::new(services);
    builtin::register_all(&mut skill_registry);

    let tool_defs = skill_registry.get_definitions();
    let skill_registry = Arc::new(Mutex::new(skill_registry));
    let dispatcher = ToolDispatcher::new(skill_registry);

    // Build session with TRUSTED policy + confirmation callback
    let policy = PermissionPolicy::from_level(PermissionLevel::Trusted, cwd.clone());
    let confirm_cb: Arc<dyn ConfirmCallback> = Arc::new(TerminalConfirmCallback);

    let mut session = Session::new(
        provider,
        context,
        dispatcher,
        config.max_tool_iterations,
    )
    .with_max_concurrent_tools(config.max_concurrent_tools as usize)
    .with_compaction_config(config.compaction.clone())
    .with_policy(policy)
    .with_confirm_callback(confirm_cb);

    let session_name = match &startup {
        StartupMode::Named(name) => Some(name.clone()),
        StartupMode::Resume => saved_session.as_ref().and_then(|s| {
            if s.agent_id.starts_with('.') {
                None
            } else {
                Some(s.agent_id.clone())
            }
        }),
        _ => None,
    };

    let mut repl_state = ReplState {
        config: config.clone(),
        registry,
        current_model_alias: resolved.alias.clone(),
        current_model_id: resolved.model_id.clone(),
        session_name,
        session_manager: sm,
    };

    let callback = DisplaySessionCallback::new();

    // Print banner
    let restored_msg = if saved_session.is_some() {
        let count = session.context.messages.len();
        format!(" | restored {count} messages")
    } else {
        String::new()
    };
    display.print_info(&format!(
        "nexus3-rs v{} | model: {} ({}){}",
        env!("CARGO_PKG_VERSION"),
        resolved.alias,
        resolved.model_id,
        restored_msg,
    ));
    display.print_info(&format!(
        "context: {} tokens | tools: {} registered",
        resolved.context_window,
        tool_defs.len(),
    ));
    if let Some(ref name) = repl_state.session_name {
        display.print_info(&format!("session: {name}"));
    }
    display.print_info("Type /help for commands.\n");

    // Add session start message if fresh
    if saved_session.is_none() {
        let start_msg = crate::context::manager::get_session_start_str(
            repl_state.session_name.as_deref(),
            Some("trusted"),
            Some(&cwd.display().to_string()),
        );
        session.context.append(Message {
            role: Role::User,
            content: start_msg,
            tool_calls: Vec::new(),
            tool_call_id: None,
            meta: Default::default(),
        });
    }

    // REPL loop
    let prompt = DefaultPrompt::new(
        DefaultPromptSegment::Basic("❯ ".into()),
        DefaultPromptSegment::Empty,
    );
    let mut line_editor = Reedline::create();

    loop {
        let sig = line_editor.read_line(&prompt);
        match sig {
            Ok(Signal::Success(line)) => {
                let input = line.trim();
                if input.is_empty() {
                    continue;
                }

                if input.starts_with('/') {
                    match handle_command(input, &mut session, &mut repl_state).await {
                        CommandResult::Quit => break,
                        CommandResult::Handled => continue,
                        CommandResult::Unknown => {
                            display.print_error(&format!("Unknown command: {input}"));
                            continue;
                        }
                    }
                }

                match session.send(input, &tool_defs, &callback).await {
                    Ok(result) => {
                        if !result.content.ends_with('\n') {
                            callback.display.finish_response();
                        }
                    }
                    Err(e) => {
                        display.print_error(&format!("{e}"));
                    }
                }
            }
            Ok(Signal::CtrlD) | Ok(Signal::CtrlC) => {
                println!();
                break;
            }
            Err(e) => {
                display.print_error(&format!("Input error: {e}"));
                break;
            }
        }
    }

    // Auto-save on exit
    let saved = snapshot_session(&session, &repl_state, &cwd);
    if let Err(e) = repl_state.session_manager.save_last_session(&saved) {
        tracing::warn!("Failed to auto-save session: {e}");
    }

    Ok(())
}

enum CommandResult {
    Quit,
    Handled,
    Unknown,
}

async fn handle_command(
    input: &str,
    session: &mut Session,
    state: &mut ReplState,
) -> CommandResult {
    let display = StreamingDisplay::new();
    let parts: Vec<&str> = input.splitn(2, ' ').collect();
    let cmd = parts[0];
    let arg = parts.get(1).copied().unwrap_or("").trim();

    match cmd {
        "/quit" | "/exit" | "/q" => CommandResult::Quit,
        "/help" => {
            display.print_info("Session Management:");
            display.print_info("  /save [name]   Save current session");
            display.print_info("  /sessions      List saved sessions");
            display.print_info("  /delete <name> Delete a saved session");
            display.print_info("");
            display.print_info("Configuration:");
            display.print_info("  /model [alias] Show or switch model");
            display.print_info("  /cwd [path]    Show or change working directory");
            display.print_info("  /compact       Force context compaction");
            display.print_info("  /status        Show token usage");
            display.print_info("");
            display.print_info("Initialization:");
            display.print_info("  /init [FILE]   Create .nexus3/ with AGENTS.md (default)");
            display.print_info("                 Options: --force, --global");
            display.print_info("");
            display.print_info("REPL Control:");
            display.print_info("  /clear         Clear terminal");
            display.print_info("  /help          Show this help");
            display.print_info("  /quit          Exit the REPL");
            CommandResult::Handled
        }
        "/compact" => {
            display.print_info("Compacting context...");
            match session.compact().await {
                Ok(msg) => display.print_info(&msg),
                Err(e) => display.print_error(&format!("Compaction failed: {e}")),
            }
            CommandResult::Handled
        }
        "/model" => {
            if arg.is_empty() {
                display.print_info(&format!(
                    "Current model: {} ({})",
                    state.current_model_alias, state.current_model_id,
                ));
                let available = state.config.list_models();
                if !available.is_empty() {
                    display.print_info(&format!("Available: {}", available.join(", ")));
                }
            } else {
                match state.config.resolve_model(Some(arg)) {
                    Ok(resolved) => {
                        match state.registry.get(
                            &resolved.provider_name,
                            &resolved.model_id,
                            resolved.reasoning,
                        ) {
                            Ok(new_provider) => {
                                session.set_provider(new_provider);
                                session.context.context_window = resolved.context_window;
                                session.context.invalidate_prompt_cache();
                                state.current_model_alias = resolved.alias.clone();
                                state.current_model_id = resolved.model_id.clone();
                                display.print_info(&format!(
                                    "Switched to {} ({}, {} tokens)",
                                    resolved.alias, resolved.model_id, resolved.context_window,
                                ));
                            }
                            Err(e) => display.print_error(&format!("Failed to create provider: {e}")),
                        }
                    }
                    Err(e) => display.print_error(&format!("Unknown model: {e}")),
                }
            }
            CommandResult::Handled
        }
        "/save" => {
            let name = if arg.is_empty() {
                match &state.session_name {
                    Some(n) => n.clone(),
                    None => {
                        display.print_error("Temp session — provide a name: /save <name>");
                        return CommandResult::Handled;
                    }
                }
            } else {
                arg.to_string()
            };

            let cwd = std::env::current_dir().unwrap_or_default();
            let saved = snapshot_session(session, state, &cwd);
            match state.session_manager.save_session(&name, &saved) {
                Ok(()) => {
                    state.session_name = Some(name.clone());
                    display.print_info(&format!("Session saved as '{name}'"));
                }
                Err(e) => display.print_error(&format!("Failed to save: {e}")),
            }
            CommandResult::Handled
        }
        "/delete" => {
            if arg.is_empty() {
                display.print_error("Usage: /delete <session-name>");
            } else {
                match state.session_manager.delete_session(arg) {
                    Ok(()) => display.print_info(&format!("Deleted session '{arg}'")),
                    Err(e) => display.print_error(&format!("Failed to delete: {e}")),
                }
            }
            CommandResult::Handled
        }
        "/sessions" => {
            let sessions = state.session_manager.list_sessions();
            if sessions.is_empty() {
                display.print_info("No saved sessions.");
            } else {
                display.print_info(&format!("Saved sessions ({}):", sessions.len()));
                for name in &sessions {
                    let marker = if state.session_name.as_deref() == Some(name) {
                        " (current)"
                    } else {
                        ""
                    };
                    display.print_info(&format!("  {name}{marker}"));
                }
            }
            CommandResult::Handled
        }
        "/status" => {
            let used = session.context.estimate_used_tokens().await;
            let available = session.context.available_tokens().await;
            let ratio = session.context.usage_ratio().await;
            let msgs = session.context.messages.len();
            display.print_info(&format!(
                "Tokens: {used} used / {available} available ({:.0}% used) | {msgs} messages",
                ratio * 100.0
            ));
            CommandResult::Handled
        }
        "/tools" => {
            display.print_info("Registered tools: (use /tools to list)");
            display.print_info("  (tool list requires registry access — use /status for summary)");
            CommandResult::Handled
        }
        "/cwd" => {
            if arg.is_empty() {
                let cwd = std::env::current_dir()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|_| "unknown".into());
                display.print_info(&format!("CWD: {cwd}"));
            } else {
                let new_cwd = std::path::Path::new(arg);
                if new_cwd.is_dir() {
                    match std::env::set_current_dir(new_cwd) {
                        Ok(()) => {
                            let resolved = std::env::current_dir()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|_| arg.into());
                            display.print_info(&format!("CWD: {resolved}"));
                        }
                        Err(e) => display.print_error(&format!("Cannot change to {arg}: {e}")),
                    }
                } else {
                    display.print_error(&format!("Not a directory: {arg}"));
                }
            }
            CommandResult::Handled
        }
        "/init" => {
            let parts: Vec<&str> = arg.split_whitespace().collect();
            let force = parts.iter().any(|p| *p == "--force" || *p == "-f");
            let global = parts.iter().any(|p| *p == "--global" || *p == "-g");

            let filename = parts
                .iter()
                .find(|p| !p.starts_with('-') && p.to_lowercase().ends_with(".md"))
                .unwrap_or(&"AGENTS.md");

            if global {
                let (success, message) = crate::cli::init::init_global(force);
                if success {
                    display.print_info(&message);
                } else {
                    display.print_error(&message);
                }
            } else {
                let cwd = std::env::current_dir().unwrap_or_default();
                let (success, message) = crate::cli::init::init_local(&cwd, force, filename);
                if success {
                    display.print_info(&message);
                } else {
                    display.print_error(&message);
                }
            }
            CommandResult::Handled
        }
        "/clear" => {
            print!("\x1b[2J\x1b[H");
            let _ = std::io::Write::flush(&mut std::io::stdout());
            CommandResult::Handled
        }
        _ => CommandResult::Unknown,
    }
}
