# Development Guide

This guide covers local setup, common workflows, and the conventions that matter most when contributing to `smart-terminal`.

## Prerequisites

- macOS or Linux
- zsh
- Rust toolchain (`rustc`, `cargo`)
- API keys for the model providers you plan to use:
  - `GROQ_API_KEY`
  - `GEMINI_API_KEY` or `GOOGLE_API_KEY`

## Local setup

### 1. Install Rust

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
```

### 2. Configure environment variables

Add the keys to your shell profile:

```bash
cat <<'EOF' >> ~/.zshrc
export GROQ_API_KEY="your_groq_api_key"
export GEMINI_API_KEY="your_gemini_api_key"
# or: export GOOGLE_API_KEY="your_gemini_api_key"
EOF
source ~/.zshrc
```

### 3. Build the project

```bash
cd /path/to/smart-terminal
cargo build
```

### 4. Run the CLI

```bash
cargo run -- --help
```

You should see the available commands:

- `next-cmd`
- `memory`
- `investigate`
- `ask` (alias for `investigate`)

An additional `sterm` executable name is built from the same CLI entry point; `smart-terminal` remains available.

## Typical development tasks

### Run the full test suite

```bash
cargo test
```

### Run the Zsh integration tests

```bash
python3 -m unittest discover -s shell/zsh/tests -v
```

These tests require Zsh and use a fake `smart-terminal` executable, so they do not call an AI provider.

### Run a focused command check

```bash
cargo run -- next-cmd "list files"
```

### Build a release binary

```bash
cargo build --release
```

### Install locally

```bash
cargo install --path .
```

## Project structure

Key source directories:

- `src/cli` — command parsing, agent wiring (`agent_setup.rs`), and terminal presentation
- `src/core` — domain types and contracts for capabilities, models, and both memory features
- `src/agent` — workflows, `AgentBuilder`, `ActionSpace` signals (`final_answer`, `update_scratchpad`, `wait_job`), centralized agent prompts (`src/agent/prompts`), and execution engines (`ReactLoop`, `ToolExecutionEngine`, `SignalDispatcher`, `ToolDispatcher`)
- `src/multithreading` — concurrent background job pool (`JobEngine`) and state store (`JobStore`)
- `src/persistence` — adapters implementing core storage contracts
- `src/providers` — LLM provider implementations
- `src/tools` — environment interaction tools; tool descriptions and guidance are declared alongside each tool
- `shell/zsh` — shell integration hook

## Contribution conventions

### Rust style

- Prefer small, clearly named modules
- Keep provider-specific code isolated in `src/providers`
- Keep LLM/tool logic in workflows or agent-specific modules rather than mixing it into the CLI layer
- Use existing abstractions before introducing new dependencies or patterns

### Design guidance

The codebase intentionally separates layers. When making changes:

- do not let `src/cli` become the home for business logic
- do not let providers leak directly into workflows unless necessary
- keep tool functionality consistent with the capability abstraction
- keep memory flows project-scoped rather than global
- keep command-memory and investigation-session contracts distinct while grouping related core memory types in `src/core/memory.rs`
- use `ProjectRootResolver` for registered-root lookup in both next-command and investigator persistence; keep the two stores' data separate
- preserve the cwd fallback for investigator sessions when no registered project root applies
- keep persistence adapters dependent on core contracts rather than agent workflows; keep file/database details out of core
- persist planner and executor `AgentSession` histories, including provider metadata; resumed histories must remain compatible with the current provider
- isolate persistence tests with temporary directories; do not load or write project-local memory/session stores from tests

### Adding an external tool

Tools use the `Capability` contract and normally should be registered in `src/core/capability.rs` through `define_tool!`.

For a typed tool:

```rust
use super::error::ToolError;
use crate::core::ToolSafety;
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(JsonSchema, Deserialize, Debug)]
pub struct ExampleArgs {
    /// Value to process.
    pub value: String,
}

define_tool! {
    pub struct ExampleTool;
    safety = ToolSafety::Safe;
    guidance = "Use this tool when the user needs an example result.";
    /// Process one string value and return the result.
    fn example(args: ExampleArgs) -> Result<String, ToolError> {
        Ok(args.value)
    }
}
```

For a no-argument tool:

```rust
define_tool! {
    pub struct ExampleTool;
    /// Return example system information.
    fn example() -> Result<String, ToolError> {
        Ok("example".to_string())
    }
}
```

The argument type must implement `JsonSchema` and `Deserialize`. The macro:

- generates `impl Capability for ToolName`;
- generates a `run` method containing the function body;
- derives metadata and provider-facing JSON schema;
- defaults safety to `ToolSafety::Safe`;
- parses JSON using `parse_tool_arguments()`;
- converts argument deserialization failures to `ToolError::ArgumentsParsing`.

Keep tool descriptions in doc comments and put optional model guidance in `guidance = "..."`. Mark mutating tools explicitly.

Add the struct to `src/tools/mod.rs`, then expose it through `CliToolProvider` in `src/cli/agent_setup.rs`:

```rust
fn executor_tools(&self) -> Vec<Box<dyn Capability>> {
    vec![Box::new(ReadDir), Box::new(ExampleTool)]
}
```

Tests should cover the tool body and the generated dispatch contract:

- valid arguments;
- missing or malformed arguments;
- null or unexpected arguments where relevant;
- tool execution failures;
- mutating/safety behavior;
- metadata name, description, schema, and safety.

### Validation before submitting

At minimum, run:

```bash
cargo test
cargo run -- --help
```

If your change affects runtime behavior, prefer an end-to-end check that exercises the command affected by the change.

## Shell integration

The zsh hook lives at:

```bash
shell/zsh/smart-terminal.plugin.zsh
```

To enable it in a shell session:

```bash
source /path/to/smart-terminal/shell/zsh/smart-terminal.plugin.zsh
```

The Rust executable and the sourced Zsh script must agree on the `next-cmd` stdout protocol. Its wire format is:

```text
SMART_TERMINAL_NEXT_CMD_V1
one-line explanation
reversibility
complete command payload, possibly multiple lines
```

The command payload consumes the rest of stdout, so never print diagnostics or additional fields to stdout after it. Send diagnostics to stderr. Keep the protocol marker synchronized between the Rust writer (`src/cli/cmds/next_cmd.rs` and `src/cli/suggestion_handoff.rs`) and the Zsh reader (`shell/zsh/smart-terminal.plugin.zsh`). Update both sides together when changing the format. The Zsh reader waits until the producer closes the stream before rendering, because a multiline command has no fixed line count.

The investigator handoff uses the same marker and field order in a private per-shell temporary directory exported as `SMART_TERMINAL_SUGGESTION_DIR`. The report remains normal CLI output; only the recommendation is written to the handoff. Zsh consumes the file once at the next prompt. `^F` copies only the command into `BUFFER`; explanation and reversibility are presentation metadata and must not be appended to the accepted command.

When changing either stream reader or writer, verify with commands containing both multiple lines and a here-document. Check that the full command appears as ghost text, the explanation follows the command and is colorized, and `^F` inserts only the command. Also verify that the integrated shell reports a clear error if it receives an unsupported protocol marker.

After rebuilding the Rust binary, make sure the interactive shell is invoking that binary (for example, check `whence -p smart-terminal`). If the Zsh script changed, reload it with `source /path/to/smart-terminal/shell/zsh/smart-terminal.plugin.zsh` or open a new shell.

For a persistent setup, include it in `~/.zshrc`:

```bash
cat <<'EOF' >> ~/.zshrc
source /path/to/smart-terminal/shell/zsh/smart-terminal.plugin.zsh
reload() {
  unset _SMART_TERMINAL_LOADED
  source ~/.zshrc
}
EOF
source ~/.zshrc
```

## Troubleshooting

### The CLI is not recognized

Make sure Cargo's binary directory is on your `PATH`:

```bash
source "$HOME/.cargo/env"
```

If installed locally with `cargo install --path .`, confirm `~/.cargo/bin` is in your path.

### API calls fail

Check that environment variables are exported in the shell that launches the app:

```bash
echo "$GROQ_API_KEY"
echo "$GEMINI_API_KEY"
```

For provider/tool-call troubleshooting, set `SMART_TERMINAL_LOG_LLM_CONTEXT=1` for a run to log full requests, including prompts and tool schemas, to `logs/app.log` beside the executable. These logs may contain sensitive shell context; unset the variable when finished.

### The shell hook does not appear

Ensure the integration file path is correct and that you ran `source ~/.zshrc` after editing it.

## Recommended workflow for contributors

1. Read this guide and the architecture overview.
2. Start with a focused feature or bug fix.
3. Validate with targeted Rust commands.
4. Keep changes small and aligned with the modular design.
5. Update docs if the command surface or architecture changes.

## Additional resources

- [README.md](../README.md)
- [CONTRIBUTING.md](../CONTRIBUTING.md)
- [docs/architecture.md](architecture.md)
