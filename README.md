# Claw - Model-Agnostic Agent CLI

A streamlined CLI coding agent that works with any LLM provider. Supports
Anthropic and OpenAI-compatible APIs (including local models via Ollama,
LM Studio, etc.).

## Quick start

```bash
# Build
cargo build --release

# Run with Anthropic
export ANTHROPIC_API_KEY="sk-ant-..."
claw --model claude-sonnet-4-20250514

# Run with OpenAI
export OPENAI_API_KEY="sk-..."
claw --provider openai --model gpt-4o

# Run with a local model (Ollama, LM Studio, etc.)
claw --provider openai --model llama3 --base-url http://localhost:11434/v1

# Single prompt mode
claw prompt "list all rust files in this directory"
```

## CLI flags

| Flag | Description | Default |
|------|-------------|---------|
| `--provider` | `anthropic` or `openai` | auto-detect from env |
| `--model` | Model name to use | provider default |
| `--base-url` | Override API base URL | provider default |
| `--max-tokens` | Max tokens per response | `4096` |

## Environment variables

| Variable | Purpose |
|----------|---------|
| `ANTHROPIC_API_KEY` | Anthropic API key (auto-selects Anthropic provider) |
| `OPENAI_API_KEY` | OpenAI API key (auto-selects OpenAI provider) |
| `CLAW_PERMISSION_MODE` | `allow-all` or `read-only` (default: `allow-all`) |

## REPL commands

| Command | Description |
|---------|-------------|
| `/help` | Show available commands |
| `/status` | Show session stats (messages, tokens) |
| `/compact` | Compact conversation history |
| `/exit` | Quit the REPL |

## Tools

The agent has access to 6 core tools:

- **bash** - Execute shell commands
- **read_file** - Read files with optional line offset/limit
- **write_file** - Write or create files
- **edit_file** - Replace text in files (find and replace)
- **glob_search** - Find files by glob pattern
- **grep_search** - Search file contents with regex

## Architecture

```
crates/
  core/       Provider-agnostic conversation runtime, session, permissions
  providers/  Anthropic + OpenAI API clients with streaming
  tools/      Tool definitions and implementations
  cli/        Binary entry point, REPL, terminal rendering
```
