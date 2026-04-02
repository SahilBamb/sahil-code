# Claw: Full Agent Platform Roadmap

A 10-phase roadmap to evolve claw from a minimal model-agnostic CLI agent into a
full-featured, extensible agent platform. Each phase is a self-contained milestone
with concrete stories. Phases build on each other but each delivers standalone value.

## Current State

We have a working 4-crate Rust workspace with:
- **core**: ConversationRuntime, ApiClient/ToolExecutor traits, Session, Permissions, UsageTracker, Compaction, SystemPromptBuilder
- **providers**: Anthropic + OpenAI streaming clients
- **tools**: 6 MVP tools (bash, read_file, write_file, edit_file, glob_search, grep_search)
- **cli**: REPL, single-prompt mode, arg parsing, spinner, basic rendering

20 passing tests, zero warnings, clean release build. But many features are stubbed
or missing. The original claw-code-main has extensive features we haven't ported,
and there are novel features beyond its scope that would make this a serious platform.

---

## Phase 1: Foundation Hardening

**Goal:** Fix every known gap, stub, and weakness in the current implementation.

### Story 1.1: Bash Timeout Enforcement
The bash tool parses `timeout` but never enforces it (`let _ = timeout;`). Implement
real timeout using `tokio::time::timeout` around `child.wait_with_output()`, matching
the original project's approach in `claw-code-main/rust/crates/runtime/src/bash.rs`.
Add `interrupted` flag and `return_code_interpretation` field to output. Also implement
background execution (`run_in_background` param) that spawns and returns a PID immediately.

**Files:** `crates/tools/src/bash.rs`

### Story 1.2: Grep Context Lines
The grep tool parses `context_lines` but ignores it. Implement before/after context
line capture in `search_file()`, matching ripgrep-style output with `--` separators
between non-contiguous groups.

**Files:** `crates/tools/src/grep_search.rs`

### Story 1.3: Session Persistence in CLI
`Session::save_to_path` and `load_from_path` exist but the CLI never uses them. Add:
- Auto-save session to `~/.claw/sessions/{id}.json` after each turn
- `--resume PATH` flag to restore a session
- `/save` slash command to explicitly save
- Session ID generation (timestamp + random suffix)

**Files:** `crates/cli/src/main.rs`, `crates/core/src/session.rs`

### Story 1.4: Interactive Permission Prompts
`PermissionMode::Prompt` is implemented in core but the CLI always passes `None` as
the prompter. Build a `CliPermissionPrompter` that:
- Prints the tool name and input preview to stderr
- Prompts `[a]llow / [d]eny / allow [s]ession` via crossterm raw mode
- "allow session" adds a persistent override for that tool for the rest of the session

Add `CLAW_PERMISSION_MODE=prompt` as a third option.

**Files:** `crates/cli/src/main.rs`, new `crates/cli/src/permissions.rs`

### Story 1.5: Automatic Compaction
Currently compaction is only manual via `/compact`. Add automatic compaction: after
each turn, check `should_compact()` and if true, run compaction and rebuild the
runtime transparently. Use the original project's approach of a continuation system
message that discourages meta-dialogue about the summary.

**Files:** `crates/cli/src/main.rs`, `crates/core/src/compact.rs`

### Story 1.6: Test Coverage Expansion
Add tests for:
- Provider message conversion (Anthropic and OpenAI) -- unit tests with no HTTP
- `execute_tool` dispatcher for unknown tools
- `PermissionMode::Prompt` with `None` prompter (should deny)
- Session load with corrupt JSON
- Bash with invalid commands
- `should_compact` threshold logic
- `grep_search` with `case_insensitive` and glob filter

**Files:** Tests across all crates

---

## Phase 2: Advanced Tool System

**Goal:** Rich tool infrastructure supporting structured output, new tools, and a
registration system.

### Story 2.1: Structured Tool Output Types
Replace `Result<String, String>` with typed output structs per tool (matching
original's `ReadFileOutput`, `WriteFileOutput`, `EditFileOutput`, `GlobSearchOutput`,
`GrepSearchOutput`, `BashCommandOutput`). Each struct implements `Serialize` and
produces consistent JSON. Add metadata fields: `duration_ms`, `truncated`, file
paths, line counts.

**Files:** All files in `crates/tools/src/`

### Story 2.2: Tool Registration System
Replace the hardcoded `match` dispatcher with a `ToolRegistry` struct:

```rust
pub struct ToolRegistry {
    tools: BTreeMap<String, Box<dyn Tool>>,
}

pub trait Tool: Send {
    fn spec(&self) -> ToolSpec;
    fn execute(&self, input: &Value) -> Result<String, String>;
}
```

This allows dynamic registration, plugin-provided tools, and per-session tool
filtering. Provide `ToolRegistry::default()` that includes all 6 built-in tools.

**Files:** `crates/tools/src/lib.rs`

### Story 2.3: New Tool -- list_directory
A dedicated directory listing tool that returns structured output (name, type, size,
modified time) rather than requiring `bash ls`. Supports depth limit for tree views.

### Story 2.4: New Tool -- web_fetch
HTTP GET a URL and return the response body as text. Useful for fetching
documentation, API responses, etc. Configurable timeout and max response size.

### Story 2.5: New Tool -- diff_files
Compare two files and return a unified diff. Useful for the agent to understand
changes without re-reading entire files.

### Story 2.6: Tool Execution Middleware
A middleware pipeline around tool execution:

```
authorize -> pre_execute hooks -> execute -> post_execute hooks -> format result
```

Hooks can log, transform input/output, enforce sandboxing rules, or collect metrics.
This is the foundation for the hooks system in Phase 7.

**Files:** `crates/core/src/conversation.rs`, new `crates/core/src/middleware.rs`

---

## Phase 3: Rich Terminal UX

**Goal:** Transform the CLI from basic text output into a polished terminal experience
with markdown rendering, syntax highlighting, and streaming UX.

### Story 3.1: Markdown Rendering with Syntax Highlighting
Port the rendering approach from the original `claw-code-main/rust/crates/rusty-claude-cli/src/render.rs`:
`pulldown-cmark` for markdown parsing + `syntect` for code highlighting. Support
headings (colored + bold), fenced code blocks with language-tagged syntax highlighting,
inline code, block quotes with `|` prefix, bullet/numbered lists.

Add `pulldown-cmark` and `syntect` to cli dependencies.

**Files:** `crates/cli/src/render.rs`, `crates/cli/Cargo.toml`

### Story 3.2: Streaming Text UX
Instead of dumping all text at once after the spinner, stream text to stdout as
`TextDelta` events arrive. Move the stdout writing from inside the provider (where
it currently lives in `anthropic.rs` and `openai.rs`) to a callback or event channel
that the CLI controls. This separates concerns: providers produce events, CLI decides
how to render them.

**Files:** `crates/core/src/conversation.rs`, `crates/providers/src/anthropic.rs`,
`crates/providers/src/openai.rs`, `crates/cli/src/main.rs`

### Story 3.3: Tool Execution Panels
When a tool is invoked, render a bordered panel:

```
+-- bash ------------------------------------+
| echo "hello world"                         |
+--------------------------------------------+
| hello world                                |
| exit: 0                                    |
+--------------------------------------------+
```

For file reads, show syntax-highlighted content. For edits, show a mini-diff.

**Files:** `crates/cli/src/render.rs`

### Story 3.4: Improved Line Editor
Port the full `InputBuffer` from the original `claw-code-main/rust/crates/rusty-claude-cli/src/input.rs`:
cursor movement (left/right/home/end), proper multiline visual rendering with `> `
continuation prompts, Esc to clear, and history recall (up/down arrow through
previous inputs).

**Files:** `crates/cli/src/input.rs`

### Story 3.5: Progress Indicators for Long Operations
Replace the single spinner with contextual progress: "Reading file...",
"Running bash (3s)...", "Searching 142 files...". Tool executors report progress
via a callback. For bash, show elapsed time ticking.

**Files:** `crates/cli/src/render.rs`, `crates/cli/src/main.rs`

---

## Phase 4: Configuration & Persistence

**Goal:** Layered configuration system, conversation history, and project context awareness.

### Story 4.1: Layered Config System
Port the config approach from the original `claw-code-main/rust/crates/runtime/src/config.rs`.
Three tiers with deep-merge:
- `~/.claw/config.json` (user-global)
- `{project}/.claw/config.json` (project)
- `{project}/.claw/config.local.json` (local, gitignored)

Config fields: `default_provider`, `default_model`, `max_tokens`, `permission_mode`,
`tools` (enable/disable list), custom `system_prompt_append`.

**Files:** New `crates/core/src/config.rs`

### Story 4.2: Project Instruction Files
Discover and include `AGENTS.md`, `CLAUDE.md`, or `.claw/instructions.md` files from
the project directory and ancestors (like the original's `discover_instruction_files`).
Append their contents to the system prompt. This lets projects define coding conventions,
architecture notes, and tool preferences.

**Files:** `crates/core/src/prompt.rs`

### Story 4.3: Conversation History Browser
Store session summaries in `~/.claw/history.json`. Add `/history` slash command that
lists recent sessions (date, first message preview, message count, token usage). Add
`--resume last` to resume the most recent session.

**Files:** `crates/cli/src/main.rs`, new `crates/core/src/history.rs`

### Story 4.4: Git Context Injection
Detect if the CWD is a git repo. If so, run `git status --short --branch` and
`git diff --stat` and inject the output into the system prompt's environment section.
This gives the model awareness of uncommitted changes, current branch, etc.

**Files:** `crates/core/src/prompt.rs`

### Story 4.5: Output Format Modes
Support `--output-format text|json|ndjson` (matching the original's `args.rs`):
- `text`: current behavior (human-readable)
- `json`: each turn outputs a JSON object with message + usage
- `ndjson`: newline-delimited JSON per event (for piping to other tools)

**Files:** `crates/cli/src/main.rs`

---

## Phase 5: Multi-Provider Intelligence

**Goal:** Make provider selection smart -- routing, fallback, cost tracking, and
model-specific optimizations.

### Story 5.1: Provider Fallback Chain
If the primary provider fails (rate limit, outage), automatically retry with a fallback:

```rust
pub struct FallbackProvider {
    primary: Box<dyn ApiClient>,
    fallback: Box<dyn ApiClient>,
}
```

Configurable via config: `fallback_provider`, `fallback_model`. Show a warning
when falling back.

**Files:** New `crates/providers/src/fallback.rs`

### Story 5.2: Cost Tracking
Track estimated cost per turn based on model pricing tables. Store cumulative cost
in session. Add `/cost` slash command showing per-turn and total cost breakdown.
Support user-defined price overrides for custom/local models ($0 by default).

**Files:** New `crates/core/src/cost.rs`, `crates/core/src/usage.rs`

### Story 5.3: Model Capability Detection
When connecting to a provider, detect or configure model capabilities:
- Supports tool use? (some local models don't)
- Max context window size
- Supports streaming?
- Supports system messages?

If the model doesn't support tools, fall back to a prompt-based tool invocation
format (JSON in the message body, parsed by the CLI).

**Files:** New `crates/providers/src/capabilities.rs`

### Story 5.4: Provider for Ollama Native API
Add a dedicated Ollama provider that uses Ollama's native `/api/chat` endpoint
(not just OpenAI-compatible mode). This gives access to Ollama-specific features:
model pulling, listing available models, and proper tool call support for models
that have it.

**Files:** New `crates/providers/src/ollama.rs`

### Story 5.5: Prompt Caching Support
For Anthropic, implement prompt caching (`cache_control` on system and tool
definitions). Track cache hit rates in usage. For long sessions this dramatically
reduces cost and latency.

**Files:** `crates/providers/src/anthropic.rs`, `crates/core/src/usage.rs`

---

## Phase 6: Safety & Sandboxing

**Goal:** Production-grade safety for autonomous tool execution.

### Story 6.1: Filesystem Sandbox
Restrict file tools to a configurable workspace root (default: CWD). Reject any
path that resolves outside the sandbox via symlinks or `..` traversal. Allow
explicit exceptions via config (`allowed_paths`).

**Files:** All file tools, new `crates/tools/src/sandbox.rs`

### Story 6.2: Bash Command Allowlist/Blocklist
Configurable patterns for bash commands:
- Block dangerous patterns by default: `rm -rf /`, `sudo`, `curl | sh`, etc.
- Allow overrides via config or explicit permission prompt
- Log all executed commands to an audit file

**Files:** `crates/tools/src/bash.rs`, new `crates/tools/src/audit.rs`

### Story 6.3: Execution Audit Trail
Log every tool execution (name, input, output, duration, permission decision)
to `~/.claw/audit/{session-id}.jsonl`. This provides a complete record for
debugging and safety review. Add `/audit` slash command to review recent actions.

**Files:** New `crates/core/src/audit.rs`

### Story 6.4: Rate Limiting
Prevent runaway agent loops: configurable max tool executions per turn
(default 16, already exists as `max_iterations`), max total tool executions per
session, max tokens per session. Surface clear errors when limits hit.

**Files:** `crates/core/src/conversation.rs`

### Story 6.5: Undo / Rollback for File Changes
Before any `write_file` or `edit_file`, save the original file content. Add
`/undo` slash command that reverts the last N file modifications. Maintain a
stack of `(path, original_content)` pairs per session.

**Files:** `crates/tools/src/write_file.rs`, `crates/tools/src/edit_file.rs`,
new `crates/core/src/undo.rs`

---

## Phase 7: Plugin & Extension System

**Goal:** Make claw extensible by third-party tools, skills, and hooks.

### Story 7.1: Plugin Manifest Format
Define a plugin format:

```
my-plugin/
  plugin.json    # name, version, tools[], hooks[]
  tool_impl.sh   # or .py, .rs (compiled)
```

`plugin.json` declares tool specs (name, description, parameters schema) and the
executable that handles them. Tools communicate via JSON over stdin/stdout.

**Files:** New `crates/plugins/` crate

### Story 7.2: Plugin Loader
Scan `~/.claw/plugins/` and `{project}/.claw/plugins/` for plugin directories.
Load their tool specs into the `ToolRegistry`. Execute plugin tools by spawning
the declared executable with JSON input on stdin, reading JSON output from stdout.

**Files:** `crates/plugins/src/loader.rs`

### Story 7.3: MCP (Model Context Protocol) Client
Implement an MCP client that can connect to MCP servers (local or remote). MCP
servers expose tools, resources, and prompts. This allows claw to use any
MCP-compatible tool server (databases, APIs, etc.).

**Files:** New `crates/mcp/` crate

### Story 7.4: Hook System
Pre/post hooks for tool execution and turn completion:

```json
{
  "hooks": {
    "pre_tool": [{"match": "bash", "command": "echo 'running bash'"}],
    "post_turn": [{"command": "notify-send 'Turn complete'"}]
  }
}
```

Hooks run shell commands with the event context available as env vars or JSON
on stdin.

**Files:** New `crates/core/src/hooks.rs`

### Story 7.5: Bundled Skills
Skills are higher-level capabilities composed of prompts + tool sequences:
- **verify**: Run tests and report results
- **commit**: Stage + commit with generated message
- **refactor**: Multi-file refactoring with validation
- **explain**: Deep code explanation with references

Skills inject additional system prompt context and may constrain available tools.

**Files:** New `crates/skills/` crate

---

## Phase 8: Multi-Agent Orchestration

**Goal:** Enable multiple agent instances working together on complex tasks.

### Story 8.1: Sub-Agent Spawning
A new tool `spawn_agent` that creates a child `ConversationRuntime` with its own
session, focused on a sub-task. The parent waits for the child to complete and
receives a summary. Each sub-agent has its own tool permissions and token budget.

**Files:** New `crates/core/src/orchestrator.rs`

### Story 8.2: Parallel Task Execution
Allow the orchestrator to spawn N sub-agents in parallel, each working on a
different file or subsystem. Collect results and present a unified summary to
the user.

**Files:** `crates/core/src/orchestrator.rs`

### Story 8.3: Agent Communication Protocol
Sub-agents can send structured messages to the parent:
- Progress updates ("editing file 3 of 7")
- Requests for clarification (escalated to user)
- File locks (prevent concurrent edits to the same file)

**Files:** `crates/core/src/orchestrator.rs`, new `crates/core/src/channel.rs`

### Story 8.4: Plan-Execute Pattern
A two-phase agent mode:
1. **Plan**: Agent analyzes the task and produces a structured plan (list of steps)
2. **Execute**: User reviews/modifies the plan, then agent executes step by step

Add `/plan` command to enter planning mode. Plans are saved and can be resumed.

**Files:** `crates/cli/src/main.rs`, new `crates/core/src/planner.rs`

---

## Phase 9: Server & Remote Mode

**Goal:** Run claw as a service, accessible from IDEs, web UIs, or other tools.

### Story 9.1: HTTP API Server
`claw serve --port 8080` starts an HTTP server with endpoints:
- `POST /sessions` -- create a new session
- `POST /sessions/{id}/turns` -- submit a user message, get streamed response (SSE)
- `GET /sessions/{id}` -- get session state
- `DELETE /sessions/{id}` -- end session

**Files:** New `crates/server/` crate

### Story 9.2: WebSocket Streaming
Alternative to SSE: WebSocket endpoint at `/sessions/{id}/ws` for bidirectional
communication. Client sends user messages, server streams assistant events.
Supports real-time tool approval (client can respond to permission prompts).

**Files:** `crates/server/`

### Story 9.3: Session Sharing
Export a session as a shareable HTML file (self-contained, styled conversation with
code blocks). Or as a markdown file. `claw export --format html|md SESSION_PATH`.

**Files:** `crates/cli/src/main.rs`, new `crates/core/src/export.rs`

### Story 9.4: Headless / CI Mode
`claw --headless --max-turns 5 "fix all linter errors"` runs without interactive
input, exits with code 0 on success, non-zero on failure. Output goes to stdout
as structured JSON. Designed for CI/CD pipelines.

**Files:** `crates/cli/src/main.rs`

---

## Phase 10: Editor & IDE Integration

**Goal:** Integrate claw into development workflows beyond the terminal.

### Story 10.1: LSP-Inspired Protocol
Define a JSON-RPC protocol for editor integration:
- `initialize` with workspace path and capabilities
- `textDocument/suggest` for inline completions
- `session/turn` for full agent interaction
- `tool/approve` for permission prompts

**Files:** New `crates/protocol/` crate

### Story 10.2: VS Code Extension
A VS Code extension that connects to the claw server (Phase 9) and provides:
- Chat panel for agent interaction
- Inline diff preview for file edits
- Permission prompt UI
- Tool execution status bar

**Files:** New `extensions/vscode/` directory (TypeScript)

### Story 10.3: Vim Mode
For the CLI REPL, implement vim-style modal editing (inspired by the original
project's `vim/` subsystem): normal mode with motions (`hjkl`, `w`, `b`, `0`, `$`),
insert mode, and visual mode for selection. Toggle with `Esc` / `i`.

**Files:** `crates/cli/src/input.rs`, new `crates/cli/src/vim.rs`

---

## Phase Dependency Graph

```
Phase 1 (Foundation) ──> Phase 2 (Tools) ──> Phase 6 (Safety) ──> Phase 8 (Multi-Agent)
       |                      |                                           |
       |──> Phase 3 (UX) ────────────────────────────────────> Phase 10 (IDE)
       |                                                              ^
       |──> Phase 4 (Config) ──> Phase 5 (Providers)                  |
                                                                      |
                                 Phase 7 (Plugins) ──> Phase 8 ──> Phase 9 (Server)
```

Phases 1-4 can largely proceed in parallel. Phase 5 depends on config. Phases 6-7
depend on the tool system. Phase 8 depends on safety + plugins being solid.
Phase 9 builds the server that Phase 10's IDE integration connects to.

## Execution Strategy

Each story is designed to be completable in a single focused session. The phases
should be executed in order, but stories within a phase can be parallelized. Every
story should include tests and should leave the project in a compilable, working state.

**Total: 10 phases, 43 stories.**
