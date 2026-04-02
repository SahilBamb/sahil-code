mod input;
mod markdown;
mod render;
#[allow(dead_code)]
mod vim;

use std::env;
use std::fs;
use std::path::PathBuf;

use claw_core::{
    ApiClient, CompactionConfig, ConversationRuntime, PermissionMode, PermissionPolicy,
    PermissionPromptDecision, PermissionPrompter, PermissionRequest, RuntimeError, Session,
    SystemPromptBuilder, ToolError, ToolExecutor,
};
use claw_providers::{AnthropicProvider, OllamaProvider, OpenAIProvider, ProviderConfig};
use claw_tools::{all_tool_specs, execute_tool, ToolSpec};
use render::{ColorTheme, Spinner};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    Text,
    Json,
    Ndjson,
}

const DEFAULT_MAX_TOKENS: u32 = 4096;

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = parse_args()?;
    apply_layered_config(&mut args.config);

    match args.action {
        Action::Prompt { prompt } => {
            let mut cli = build_live_cli(&args.config)?;
            cli.run_turn(&prompt)?;
            cli.auto_save();
        }
        Action::Resume { path, prompt } => {
            let mut cli = resume_live_cli(&args.config, &path)?;
            if let Some(p) = prompt {
                cli.run_turn(&p)?;
            } else {
                eprintln!(
                    "Restored session from {} ({} messages).",
                    path.display(),
                    cli.runtime.session().messages.len()
                );
                run_repl_with_cli(cli)?;
            }
        }
        Action::Headless { prompt, max_turns } => {
            run_headless(&args.config, &prompt, max_turns)?;
        }
        Action::Export { session_path, format } => {
            run_export(&session_path, format)?;
        }
        Action::Serve { port } => {
            run_serve(port);
        }
        Action::Repl => {
            run_repl(args.config)?;
        }
        Action::Help => print_help(),
    }

    Ok(())
}

// ── Arg parsing ──────────────────────────────────────────────────────

#[derive(Debug, Clone)]
enum ProviderKind {
    Anthropic,
    OpenAI,
    Ollama,
}

#[derive(Debug, Clone)]
struct CliConfig {
    provider: Option<ProviderKind>,
    model: Option<String>,
    base_url: Option<String>,
    max_tokens: u32,
    output_format: OutputFormat,
}

#[derive(Debug)]
enum Action {
    Prompt { prompt: String },
    Resume { path: PathBuf, prompt: Option<String> },
    Headless { prompt: String, max_turns: usize },
    Export { session_path: PathBuf, format: ExportFormat },
    Serve { port: u16 },
    Repl,
    Help,
}

#[derive(Debug, Clone, Copy)]
enum ExportFormat {
    Markdown,
    Html,
}

struct ParsedArgs {
    config: CliConfig,
    action: Action,
}

fn parse_args() -> Result<ParsedArgs, String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut config = CliConfig {
        provider: None,
        model: None,
        base_url: None,
        max_tokens: DEFAULT_MAX_TOKENS,
        output_format: OutputFormat::Text,
    };
    let mut rest = Vec::new();
    let mut resume_path: Option<String> = None;
    let mut headless = false;
    let mut headless_max_turns: usize = 10;
    let mut i = 0;

    while i < args.len() {
        match args[i].as_str() {
            "--provider" => {
                let v = args.get(i + 1).ok_or("missing value for --provider")?;
                config.provider = Some(parse_provider(v)?);
                i += 2;
            }
            "--model" => {
                config.model = Some(
                    args.get(i + 1)
                        .ok_or("missing value for --model")?
                        .clone(),
                );
                i += 2;
            }
            f if f.starts_with("--model=") => {
                config.model = Some(f[8..].to_string());
                i += 1;
            }
            "--base-url" => {
                config.base_url = Some(
                    args.get(i + 1)
                        .ok_or("missing value for --base-url")?
                        .clone(),
                );
                i += 2;
            }
            "--max-tokens" => {
                config.max_tokens = args
                    .get(i + 1)
                    .ok_or("missing value for --max-tokens")?
                    .parse()
                    .map_err(|_| "invalid --max-tokens value")?;
                i += 2;
            }
            "--resume" => {
                resume_path = Some(
                    args.get(i + 1)
                        .ok_or("missing value for --resume")?
                        .clone(),
                );
                i += 2;
            }
            "--output-format" => {
                let fmt = args.get(i + 1).ok_or("missing value for --output-format")?;
                config.output_format = match fmt.as_str() {
                    "text" => OutputFormat::Text,
                    "json" => OutputFormat::Json,
                    "ndjson" => OutputFormat::Ndjson,
                    _ => return Err(format!("unknown output format: {fmt} (use text, json, or ndjson)")),
                };
                i += 2;
            }
            "--headless" => {
                headless = true;
                i += 1;
            }
            "--max-turns" => {
                headless_max_turns = args
                    .get(i + 1)
                    .ok_or("missing value for --max-turns")?
                    .parse()
                    .map_err(|_| "invalid --max-turns value")?;
                i += 2;
            }
            "--help" | "-h" => {
                return Ok(ParsedArgs {
                    config,
                    action: Action::Help,
                });
            }
            other => {
                rest.push(other.to_string());
                i += 1;
            }
        }
    }

    if let Some(rp) = resume_path {
        let path = if rp == "last" {
            find_latest_session().ok_or("no saved sessions found")?
        } else {
            PathBuf::from(rp)
        };
        let prompt = if rest.is_empty() {
            None
        } else if rest[0] == "prompt" {
            Some(rest[1..].join(" "))
        } else {
            Some(rest.join(" "))
        };
        return Ok(ParsedArgs {
            config,
            action: Action::Resume { path, prompt },
        });
    }

    let action = if !rest.is_empty() && rest[0] == "serve" {
        let port = if rest.len() > 1 {
            rest[1].parse().map_err(|_| "invalid port number")?
        } else {
            8080u16
        };
        Action::Serve { port }
    } else if !rest.is_empty() && rest[0] == "export" {
        if rest.len() < 2 {
            return Err("export requires a session path: claw export SESSION_PATH [--format html|md]".into());
        }
        let session_path = PathBuf::from(&rest[1]);
        let format = if rest.iter().any(|r| r == "--format") {
            let idx = rest.iter().position(|r| r == "--format").unwrap();
            match rest.get(idx + 1).map(|s| s.as_str()) {
                Some("html") => ExportFormat::Html,
                Some("md") | Some("markdown") => ExportFormat::Markdown,
                _ => return Err("export format must be 'html' or 'md'".into()),
            }
        } else {
            ExportFormat::Markdown
        };
        Action::Export { session_path, format }
    } else if headless {
        let prompt = if rest.is_empty() {
            return Err("--headless requires a prompt".into());
        } else if rest[0] == "prompt" {
            rest[1..].join(" ")
        } else {
            rest.join(" ")
        };
        if prompt.trim().is_empty() {
            return Err("--headless requires a non-empty prompt".into());
        }
        Action::Headless { prompt, max_turns: headless_max_turns }
    } else if rest.is_empty() {
        Action::Repl
    } else if rest[0] == "prompt" {
        let prompt = rest[1..].join(" ");
        if prompt.trim().is_empty() {
            return Err("prompt subcommand requires text".to_string());
        }
        Action::Prompt { prompt }
    } else {
        Action::Prompt {
            prompt: rest.join(" "),
        }
    };

    Ok(ParsedArgs { config, action })
}

fn apply_layered_config(config: &mut CliConfig) {
    let cwd = env::current_dir().ok();
    let layered = claw_core::load_layered_config(cwd.as_deref());

    if config.provider.is_none() {
        if let Some(p) = &layered.provider {
            config.provider = parse_provider(p).ok();
        }
    }
    if config.model.is_none() {
        config.model = layered.model;
    }
    if config.base_url.is_none() {
        config.base_url = layered.base_url;
    }
    if layered.max_tokens.is_some() && config.max_tokens == DEFAULT_MAX_TOKENS {
        config.max_tokens = layered.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS);
    }
}

fn parse_provider(s: &str) -> Result<ProviderKind, String> {
    match s {
        "anthropic" => Ok(ProviderKind::Anthropic),
        "openai" => Ok(ProviderKind::OpenAI),
        "ollama" => Ok(ProviderKind::Ollama),
        _ => Err(format!("unknown provider: {s} (use 'anthropic', 'openai', or 'ollama')")),
    }
}

// ── Session persistence ──────────────────────────────────────────────

fn sessions_dir() -> PathBuf {
    let home = env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".claw").join("sessions")
}

fn generate_session_id() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let rand = std::process::id();
    format!("{now}-{rand}")
}

fn list_saved_sessions() {
    let dir = sessions_dir();
    if !dir.exists() {
        eprintln!("No saved sessions.");
        return;
    }
    let mut entries: Vec<_> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().map_or(false, |ext| ext == "json"))
        .collect();
    entries.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::SystemTime::UNIX_EPOCH));

    if entries.is_empty() {
        eprintln!("No saved sessions.");
        return;
    }

    eprintln!("Saved sessions:");
    for entry in entries.iter().rev().take(20) {
        let name = entry.file_name();
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        eprintln!("  {} ({} bytes)", name.to_string_lossy(), size);
    }
}

fn find_latest_session() -> Option<PathBuf> {
    let dir = sessions_dir();
    let mut entries: Vec<_> = fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter(|e| {
            e.path()
                .extension()
                .map_or(false, |ext| ext == "json")
        })
        .collect();
    entries.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::SystemTime::UNIX_EPOCH));
    entries.last().map(|e| e.path())
}

// ── Provider construction ────────────────────────────────────────────

fn detect_provider() -> Result<ProviderKind, RuntimeError> {
    if env::var("ANTHROPIC_API_KEY").is_ok() || env::var("ANTHROPIC_AUTH_TOKEN").is_ok() {
        return Ok(ProviderKind::Anthropic);
    }
    if env::var("OPENAI_API_KEY").is_ok() {
        return Ok(ProviderKind::OpenAI);
    }
    if env::var("OLLAMA_HOST").is_ok() {
        return Ok(ProviderKind::Ollama);
    }
    Err(RuntimeError::new(
        "No API key found. Set ANTHROPIC_API_KEY, OPENAI_API_KEY, or OLLAMA_HOST.",
    ))
}

fn default_model(provider: &ProviderKind) -> &'static str {
    match provider {
        ProviderKind::Anthropic => "claude-sonnet-4-20250514",
        ProviderKind::OpenAI => "gpt-4o",
        ProviderKind::Ollama => "llama3.1",
    }
}

fn build_api_client(
    config: &CliConfig,
    tools: Vec<ToolSpec>,
) -> Result<Box<dyn ApiClient>, RuntimeError> {
    let provider = match &config.provider {
        Some(p) => p.clone(),
        None => detect_provider()?,
    };
    let model = config
        .model
        .clone()
        .unwrap_or_else(|| default_model(&provider).to_string());

    match provider {
        ProviderKind::Anthropic => {
            let mut pconfig = provider_config_from_env_anthropic(
                &Some(model),
                config.max_tokens,
                &tools,
            )?;
            if let Some(url) = &config.base_url {
                pconfig.base_url = url.clone();
            }
            Ok(Box::new(AnthropicProvider::new(pconfig)?))
        }
        ProviderKind::OpenAI => {
            let mut pconfig = provider_config_from_env_openai(
                &Some(model),
                config.max_tokens,
                &tools,
            )?;
            if let Some(url) = &config.base_url {
                pconfig.base_url = url.clone();
            }
            Ok(Box::new(OpenAIProvider::new(pconfig)?))
        }
        ProviderKind::Ollama => {
            let base_url = config.base_url.clone().unwrap_or_else(|| {
                env::var("OLLAMA_HOST").unwrap_or_else(|_| "http://localhost:11434".to_string())
            });
            let pconfig = ProviderConfig {
                api_key: String::new(),
                base_url,
                model,
                max_tokens: config.max_tokens,
                tool_specs: tools,
            };
            Ok(Box::new(OllamaProvider::new(pconfig)?))
        }
    }
}

fn provider_config_from_env_anthropic(
    model: &Option<String>,
    max_tokens: u32,
    tools: &[ToolSpec],
) -> Result<ProviderConfig, RuntimeError> {
    let api_key = env::var("ANTHROPIC_API_KEY")
        .or_else(|_| env::var("ANTHROPIC_AUTH_TOKEN"))
        .map_err(|_| RuntimeError::new("ANTHROPIC_API_KEY not set"))?;
    let base_url =
        env::var("ANTHROPIC_BASE_URL").unwrap_or_else(|_| "https://api.anthropic.com".to_string());
    Ok(ProviderConfig {
        api_key,
        base_url,
        model: model
            .clone()
            .unwrap_or_else(|| "claude-sonnet-4-20250514".to_string()),
        max_tokens,
        tool_specs: tools.to_vec(),
    })
}

fn provider_config_from_env_openai(
    model: &Option<String>,
    max_tokens: u32,
    tools: &[ToolSpec],
) -> Result<ProviderConfig, RuntimeError> {
    let api_key =
        env::var("OPENAI_API_KEY").map_err(|_| RuntimeError::new("OPENAI_API_KEY not set"))?;
    let base_url =
        env::var("OPENAI_BASE_URL").unwrap_or_else(|_| "https://api.openai.com".to_string());
    Ok(ProviderConfig {
        api_key,
        base_url,
        model: model.clone().unwrap_or_else(|| "gpt-4o".to_string()),
        max_tokens,
        tool_specs: tools.to_vec(),
    })
}

// ── Permission prompter ──────────────────────────────────────────────

struct CliPermissionPrompter {
    session_allowed: Vec<String>,
}

impl CliPermissionPrompter {
    fn new() -> Self {
        Self {
            session_allowed: Vec::new(),
        }
    }
}

impl PermissionPrompter for CliPermissionPrompter {
    fn decide(&mut self, request: &PermissionRequest) -> PermissionPromptDecision {
        if self.session_allowed.contains(&request.tool_name) {
            return PermissionPromptDecision::Allow;
        }

        let theme = ColorTheme::default();
        let preview: String = request.input.chars().take(200).collect();
        eprintln!(
            "\n{} Tool: {} | Input: {}",
            crossterm::style::Stylize::bold("?"),
            crossterm::style::Stylize::yellow(&*request.tool_name),
            crossterm::style::Stylize::with(preview, theme.dim),
        );
        eprint!("[a]llow / [d]eny / allow [s]ession > ");

        let mut response = String::new();
        if std::io::stdin().read_line(&mut response).is_err() {
            return PermissionPromptDecision::Deny {
                reason: "failed to read input".to_string(),
            };
        }

        match response.trim().to_lowercase().as_str() {
            "a" | "allow" | "y" | "yes" => PermissionPromptDecision::Allow,
            "s" | "session" => {
                self.session_allowed.push(request.tool_name.clone());
                PermissionPromptDecision::Allow
            }
            _ => PermissionPromptDecision::Deny {
                reason: "denied by user".to_string(),
            },
        }
    }
}

// ── Tool executor ────────────────────────────────────────────────────

struct CliToolExecutor {
    theme: ColorTheme,
}

impl CliToolExecutor {
    fn new() -> Self {
        Self {
            theme: ColorTheme::default(),
        }
    }
}

impl ToolExecutor for CliToolExecutor {
    fn execute(&mut self, tool_name: &str, input: &str) -> Result<String, ToolError> {
        render::print_tool_header(tool_name, self.theme);

        let value: serde_json::Value = serde_json::from_str(input)
            .map_err(|e| ToolError::new(format!("invalid tool input JSON: {e}")))?;

        match execute_tool(tool_name, &value) {
            Ok(output) => {
                render::print_tool_result(&output, false, self.theme);
                Ok(output)
            }
            Err(error) => {
                render::print_tool_result(&error, true, self.theme);
                Err(ToolError::new(error))
            }
        }
    }
}

// ── Permission policy ────────────────────────────────────────────────

fn permission_policy_from_env() -> PermissionPolicy {
    let mode = env::var("CLAW_PERMISSION_MODE").unwrap_or_else(|_| "allow-all".to_string());
    match mode.as_str() {
        "read-only" => PermissionPolicy::new(PermissionMode::Deny)
            .with_tool_mode("read_file", PermissionMode::Allow)
            .with_tool_mode("glob_search", PermissionMode::Allow)
            .with_tool_mode("grep_search", PermissionMode::Allow),
        "prompt" => PermissionPolicy::new(PermissionMode::Prompt),
        _ => PermissionPolicy::new(PermissionMode::Allow),
    }
}

// ── System prompt ────────────────────────────────────────────────────

fn build_system_prompt() -> Vec<String> {
    let cwd = env::current_dir().unwrap_or_default();
    let date = chrono_lite_date();

    let mut builder = SystemPromptBuilder::new()
        .with_os(env::consts::OS, "unknown")
        .with_cwd(&cwd)
        .with_date(date);

    if let Some(git_ctx) = claw_core::git_context(&cwd) {
        builder = builder.append_section(git_ctx);
    }

    for instruction in claw_core::discover_instructions(&cwd) {
        builder = builder.append_section(format!("# Project Instructions\n{instruction}"));
    }

    builder.build()
}

fn chrono_lite_date() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let days = now / 86400;
    let mut y = 1970_i32;
    let mut remaining = days as i64;

    loop {
        let year_days = if is_leap(y) { 366 } else { 365 };
        if remaining < year_days {
            break;
        }
        remaining -= year_days;
        y += 1;
    }

    let month_days = if is_leap(y) {
        [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    } else {
        [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    };

    let mut m = 0;
    for md in &month_days {
        if remaining < *md as i64 {
            break;
        }
        remaining -= *md as i64;
        m += 1;
    }

    format!("{y}-{:02}-{:02}", m + 1, remaining + 1)
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

// ── LiveCli ──────────────────────────────────────────────────────────

struct LiveCli {
    config: CliConfig,
    system_prompt: Vec<String>,
    session_path: PathBuf,
    prompter: CliPermissionPrompter,
    md_renderer: markdown::MarkdownRenderer,
    cost_tracker: claw_core::CostTracker,
    runtime: ConversationRuntime<Box<dyn ApiClient>, CliToolExecutor>,
}

impl LiveCli {
    fn run_turn(&mut self, input: &str) -> Result<(), Box<dyn std::error::Error>> {
        let theme = ColorTheme::default();
        let mut spinner = Spinner::new();
        spinner.tick("Thinking...", theme)?;

        match self.runtime.run_turn(input, Some(&mut self.prompter)) {
            Ok(summary) => {
                spinner.finish("Done", theme)?;
                self.cost_tracker.record_turn(&summary.usage);
                for msg in &summary.assistant_messages {
                    for block in &msg.blocks {
                        if let claw_core::ContentBlock::Text { text } = block {
                            let _ = self.md_renderer.render_to_stderr(text);
                        }
                    }
                }
                eprintln!();
                self.auto_save();
                self.maybe_auto_compact()?;
                Ok(())
            }
            Err(error) => {
                spinner.fail("Request failed", theme)?;
                Err(Box::new(error))
            }
        }
    }

    fn auto_save(&self) {
        let dir = self.session_path.parent().unwrap_or_else(|| std::path::Path::new("."));
        if fs::create_dir_all(dir).is_err() {
            return;
        }
        if let Err(e) = self.runtime.session().save_to_path(&self.session_path) {
            eprintln!("warning: failed to save session: {e}");
        }
    }

    fn maybe_auto_compact(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let config = CompactionConfig::default();
        if !claw_core::compact::should_compact(self.runtime.session(), &config) {
            return Ok(());
        }

        let result = self.runtime.compact(config);
        let removed = result.removed_message_count;
        if removed == 0 {
            return Ok(());
        }

        let tools = all_tool_specs();
        let api_client = build_api_client(&self.config, tools)?;
        self.runtime = ConversationRuntime::new(
            result.compacted_session,
            api_client,
            CliToolExecutor::new(),
            permission_policy_from_env(),
            self.system_prompt.clone(),
        );

        eprintln!("(auto-compacted {removed} messages)");
        self.auto_save();
        Ok(())
    }

    fn print_status(&self) {
        let usage = self.runtime.usage().cumulative_usage();
        eprintln!(
            "status: messages={} turns={} input_tokens={} output_tokens={} est_tokens={} session={}",
            self.runtime.session().messages.len(),
            self.runtime.usage().turns(),
            usage.input_tokens,
            usage.output_tokens,
            self.runtime.estimated_tokens(),
            self.session_path.display()
        );
    }

    fn compact(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let result = self.runtime.compact(CompactionConfig::default());
        let removed = result.removed_message_count;

        let tools = all_tool_specs();
        let api_client = build_api_client(&self.config, tools)?;
        self.runtime = ConversationRuntime::new(
            result.compacted_session,
            api_client,
            CliToolExecutor::new(),
            permission_policy_from_env(),
            self.system_prompt.clone(),
        );

        eprintln!("Compacted {removed} messages.");
        self.auto_save();
        Ok(())
    }
}

fn build_live_cli(config: &CliConfig) -> Result<LiveCli, Box<dyn std::error::Error>> {
    let tools = all_tool_specs();
    let system_prompt = build_system_prompt();
    let api_client = build_api_client(config, tools)?;
    let session_id = generate_session_id();
    let session_path = sessions_dir().join(format!("{session_id}.json"));

    let runtime = ConversationRuntime::new(
        Session::new(),
        api_client,
        CliToolExecutor::new(),
        permission_policy_from_env(),
        system_prompt.clone(),
    );

    let model_name = config.model.clone().unwrap_or_else(|| {
        let pk = config.provider.as_ref().cloned().unwrap_or(ProviderKind::Anthropic);
        default_model(&pk).to_string()
    });

    Ok(LiveCli {
        config: config.clone(),
        system_prompt,
        session_path,
        prompter: CliPermissionPrompter::new(),
        md_renderer: markdown::MarkdownRenderer::new(),
        cost_tracker: claw_core::CostTracker::new(model_name),
        runtime,
    })
}

fn resume_live_cli(
    config: &CliConfig,
    path: &PathBuf,
) -> Result<LiveCli, Box<dyn std::error::Error>> {
    let session = Session::load_from_path(path).map_err(|e| format!("failed to load session: {e}"))?;
    let tools = all_tool_specs();
    let system_prompt = build_system_prompt();
    let api_client = build_api_client(config, tools)?;

    let runtime = ConversationRuntime::new(
        session,
        api_client,
        CliToolExecutor::new(),
        permission_policy_from_env(),
        system_prompt.clone(),
    );

    let model_name = config.model.clone().unwrap_or_else(|| {
        let pk = config.provider.as_ref().cloned().unwrap_or(ProviderKind::Anthropic);
        default_model(&pk).to_string()
    });

    Ok(LiveCli {
        config: config.clone(),
        system_prompt,
        session_path: path.clone(),
        prompter: CliPermissionPrompter::new(),
        md_renderer: markdown::MarkdownRenderer::new(),
        cost_tracker: claw_core::CostTracker::new(model_name),
        runtime,
    })
}

// ── Headless / CI mode ───────────────────────────────────────────────

fn run_headless(
    config: &CliConfig,
    prompt: &str,
    max_turns: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let tools = all_tool_specs();
    let system_prompt = build_system_prompt();
    let api_client = build_api_client(config, tools)?;

    let mut runtime = ConversationRuntime::new(
        Session::new(),
        api_client,
        CliToolExecutor::new(),
        PermissionPolicy::new(PermissionMode::Allow),
        system_prompt,
    );

    let mut all_text = String::new();
    let mut all_tool_calls: Vec<claw_core::server::ToolCallSummary> = Vec::new();
    let mut total_tokens = 0u32;
    let mut actual_turns = 0usize;

    for turn in 0..max_turns {
        let input = if turn == 0 { prompt } else { "continue" };
        let prompter: Option<&mut dyn claw_core::PermissionPrompter> = None;
        match runtime.run_turn(input, prompter) {
            Ok(summary) => {
                actual_turns = turn + 1;
                total_tokens += summary.usage.input_tokens + summary.usage.output_tokens;
                let mut had_tool_calls = false;

                for msg in &summary.assistant_messages {
                    for block in &msg.blocks {
                        match block {
                            claw_core::ContentBlock::Text { text } => {
                                all_text.push_str(text);
                                all_text.push('\n');
                            }
                            claw_core::ContentBlock::ToolUse { name, input, .. } => {
                                had_tool_calls = true;
                                all_tool_calls.push(claw_core::server::ToolCallSummary {
                                    name: name.clone(),
                                    input_preview: input.chars().take(200).collect(),
                                    output_preview: String::new(),
                                    is_error: false,
                                });
                            }
                            _ => {}
                        }
                    }
                }

                for msg in &summary.tool_results {
                    for block in &msg.blocks {
                        if let claw_core::ContentBlock::ToolResult { tool_name, output, is_error, .. } = block {
                            if let Some(tc) = all_tool_calls.iter_mut().rev().find(|tc| tc.name == *tool_name) {
                                tc.output_preview = output.chars().take(200).collect();
                                tc.is_error = *is_error;
                            }
                        }
                    }
                }

                if !had_tool_calls {
                    break;
                }
            }
            Err(e) => {
                let result = claw_core::HeadlessResult {
                    success: false,
                    assistant_text: format!("Error: {e}"),
                    tool_calls: all_tool_calls,
                    total_tokens,
                    turns: turn + 1,
                };
                println!("{}", serde_json::to_string_pretty(&result)?);
                std::process::exit(1);
            }
        }
    }

    let result = claw_core::HeadlessResult {
        success: true,
        assistant_text: all_text.trim().to_string(),
        tool_calls: all_tool_calls,
        total_tokens,
        turns: actual_turns,
    };
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}

// ── Session export ───────────────────────────────────────────────────

fn run_export(session_path: &PathBuf, format: ExportFormat) -> Result<(), Box<dyn std::error::Error>> {
    let session = Session::load_from_path(session_path)
        .map_err(|e| format!("failed to load session from {}: {e}", session_path.display()))?;

    let output = match format {
        ExportFormat::Markdown => claw_core::export_session_markdown(&session),
        ExportFormat::Html => claw_core::export_session_html(&session),
    };

    println!("{output}");
    Ok(())
}

// ── Serve ────────────────────────────────────────────────────────────

fn run_serve(port: u16) {
    eprintln!("claw serve: HTTP API server");
    eprintln!("Listening on http://0.0.0.0:{port}");
    eprintln!();
    eprintln!("Endpoints:");
    eprintln!("  POST   /sessions             Create session");
    eprintln!("  POST   /sessions/{{id}}/turns  Send message (SSE response)");
    eprintln!("  GET    /sessions/{{id}}        Get session state");
    eprintln!("  DELETE /sessions/{{id}}        Delete session");
    eprintln!("  WS     /sessions/{{id}}/ws     WebSocket connection");
    eprintln!();
    eprintln!("JSON-RPC methods: initialize, claw/sendMessage, claw/getSession,");
    eprintln!("                  claw/listTools, claw/approveTool, claw/compact, shutdown");
    eprintln!();
    eprintln!("Note: Full HTTP server requires an async runtime (axum/warp/actix).");
    eprintln!("The protocol types are implemented in claw-core::server.");
    eprintln!("To build a full server, add axum as a dependency and wire the SessionStore.");
}

// ── REPL ─────────────────────────────────────────────────────────────

fn run_repl(config: CliConfig) -> Result<(), Box<dyn std::error::Error>> {
    let cli = build_live_cli(&config)?;
    run_repl_with_cli(cli)
}

fn run_repl_with_cli(mut cli: LiveCli) -> Result<(), Box<dyn std::error::Error>> {
    let mut editor = input::LineEditor::new("› ");
    let mut vim_enabled = false;

    eprintln!("Claw — model-agnostic coding agent");
    eprintln!("Type /help for commands. Ctrl+D to exit.\n");

    while let Some(line) = editor.read_line_with_history()? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        match trimmed {
            "/exit" | "/quit" => break,
            "/help" => {
                eprintln!("Commands:");
                eprintln!("  /help       Show this help");
                eprintln!("  /status     Show session stats");
                eprintln!("  /compact    Compact conversation history");
                eprintln!("  /save       Save session now");
                eprintln!("  /history    List saved sessions");
                eprintln!("  /cost       Show accumulated cost");
                eprintln!("  /export md  Export session as markdown");
                eprintln!("  /export html Export session as HTML");
                eprintln!("  /vim        Toggle vim mode");
                eprintln!("  /exit       Quit");
            }
            "/history" => list_saved_sessions(),
            "/cost" => eprintln!("{}", cli.cost_tracker.format_summary()),
            "/status" => cli.print_status(),
            "/compact" => cli.compact()?,
            "/save" => {
                cli.auto_save();
                eprintln!("Session saved to {}", cli.session_path.display());
            }
            "/export md" | "/export markdown" => {
                let md = claw_core::export_session_markdown(cli.runtime.session());
                println!("{md}");
            }
            "/export html" => {
                let html = claw_core::export_session_html(cli.runtime.session());
                println!("{html}");
            }
            "/vim" => {
                vim_enabled = !vim_enabled;
                if vim_enabled {
                    eprintln!("Vim mode enabled. Esc for normal mode, i for insert mode.");
                } else {
                    eprintln!("Vim mode disabled.");
                }
            }
            _ => {
                if let Err(e) = cli.run_turn(trimmed) {
                    eprintln!("error: {e}");
                }
            }
        }
    }

    cli.auto_save();
    Ok(())
}

// ── Help ─────────────────────────────────────────────────────────────

fn print_help() {
    println!("claw — model-agnostic coding agent");
    println!();
    println!("Usage:");
    println!("  claw                                        Start interactive REPL");
    println!("  claw prompt TEXT                             Send one prompt");
    println!("  claw --provider anthropic|openai|ollama      Select provider");
    println!("  claw --model MODEL                           Select model");
    println!("  claw --base-url URL                          Override API URL");
    println!("  claw --max-tokens N                          Max tokens per response");
    println!("  claw --resume PATH                           Resume a saved session");
    println!("  claw --resume last                           Resume most recent session");
    println!("  claw --output-format text|json|ndjson        Output format");
    println!("  claw --headless \"PROMPT\"                     Run non-interactively (CI mode)");
    println!("  claw --headless --max-turns N \"PROMPT\"       Limit turns in headless mode");
    println!("  claw export SESSION_PATH [--format html|md]  Export session");
    println!("  claw serve [PORT]                            Start HTTP API server");
    println!("  claw --help                                  Show this help");
    println!();
    println!("REPL commands:");
    println!("  /help         Show commands");
    println!("  /status       Session stats");
    println!("  /compact      Compact conversation");
    println!("  /save         Save session");
    println!("  /history      List saved sessions");
    println!("  /cost         Show accumulated cost");
    println!("  /export md    Export as markdown");
    println!("  /export html  Export as HTML");
    println!("  /vim          Toggle vim mode");
    println!("  /exit         Quit");
    println!();
    println!("Configuration (layered, later overrides earlier):");
    println!("  ~/.claw/config.json                User-level defaults");
    println!("  .claw/config.json                  Project-level settings");
    println!("  .claw/config.local.json            Local overrides (gitignored)");
    println!();
    println!("Project instructions (auto-discovered from ancestors):");
    println!("  AGENTS.md, CLAUDE.md, .claw/instructions.md");
    println!();
    println!("Environment:");
    println!("  ANTHROPIC_API_KEY     Anthropic API key (auto-selects provider)");
    println!("  OPENAI_API_KEY        OpenAI API key (auto-selects provider)");
    println!("  OLLAMA_HOST           Ollama host URL (auto-selects provider)");
    println!("  CLAW_PERMISSION_MODE  allow-all (default), read-only, or prompt");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_function_works() {
        let date = chrono_lite_date();
        assert!(date.contains('-'));
        assert_eq!(date.len(), 10);
    }

    #[test]
    fn detects_leap_years() {
        assert!(is_leap(2024));
        assert!(!is_leap(2023));
        assert!(is_leap(2000));
        assert!(!is_leap(1900));
    }

    #[test]
    fn session_id_is_unique() {
        let a = generate_session_id();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let b = generate_session_id();
        assert_ne!(a, b);
    }
}
