# Architecture

This document explains how the project is structured and how the runtime moves from CLI input to LLM-driven command generation or investigation.

## Project overview

`smart-terminal` is a Rust CLI that augments shell usage with:

- `next-cmd`: suggests the next shell command from context
- `investigate`: answers questions about the local filesystem, repo, or environment
- `memory`: stores project-scoped interaction history for future shell suggestions
- `tune`: manages saved user preferences for command generation, scoped to a terminal session or globally

The project is organized around a clean separation of concerns:

- CLI entrypoints and command parsing
- core abstractions for LLM providers, capabilities, and session state
- workflow logic for each feature
- provider-specific adapters for Groq, OpenRouter, and Google Gemini (with a shared OpenAI-compatible protocol layer)
- reusable shell and filesystem tools

## Architecture diagrams

### Dependency & Layering Graph

```mermaid
flowchart TB
    CLI["CLI Layer (src/cli) - Composition Root & Presenter"]
    Agent["Agent Layer (src/agent) - Workflows, ReactLoop & ActionSpace"]
    Jobs["Job Pool (src/multithreading) - Background Execution"]
    Providers["Providers (src/providers) - Google, Groq & OpenRouter"]
    Persistence["Persistence (src/persistence) - Memory & Sessions"]
    Tools["Tools (src/tools) - Bash, Filesystem, Git, Docker"]
    Core["Core (src/core) - Contracts & Domain Types"]

    CLI --> Agent
    CLI --> Providers
    CLI --> Persistence
    CLI --> Tools

    Agent --> Jobs
    Agent --> Core
    Providers --> Core
    Persistence --> Core
    Tools --> Core
```

### Runtime & Tool Execution Flow

```mermaid
flowchart LR
    Input["CLI Input"] --> Router["Router & Workflow"]
    Router --> Agent["ReactLoop + ActionSpace"]
    Agent --> LLM["LLM Provider"]
    LLM --> Engine["ToolExecutionEngine"]

    Engine -->|Signals| Signals["Control Signals (final_answer, scratchpad, wait_job)"]
    Engine -->|Tools| Pool["JobEngine (<=1s inline, >1s Job ID)"]

    Pool --> Agent
    Signals -->|continue| Agent
    Signals -->|final_answer| Output["Presenter & Zsh Handoff"]
```

## High-level layering

The following layers are intentionally distinct:

### 1. CLI layer
Location: `src/cli`

Responsibilities:

- parse CLI arguments via Clap
- route commands to the appropriate workflow
- render terminal output and tool call progress

Main files:

- `src/main.rs`, `src/bin/sterm.rs` — `smart-terminal` and `sterm` binary entrypoints
- `src/cli/cli.rs` — top-level command definitions (`next-cmd`, `memory`, `tune`, `investigate` / `ask`)
- `src/cli/config.rs` — runtime configuration and saved user-preference resolution
- `src/cli/entrypoint.rs` — Tokio runtime setup and `Router::dispatch`
- `src/cli/agent_setup.rs` — `CliToolProvider` wiring concrete tools into workflows
- `src/cli/cmds/*.rs` — command-specific execution entrypoints, including preference editing in `tune.rs`
- `src/cli/presenters/*.rs` — unified terminal rendering (`render.rs`), spinner, and approval prompts
- `src/cli/suggestion_handoff.rs` — Zsh command handoff via `SMART_TERMINAL_SUGGESTION_DIR`

### 2. Core layer
Location: `src/core`

Responsibilities:

- define reusable contracts and domain types for providers, capabilities, agent sessions, command memory, and investigation sessions
- centralize error types and model metadata
- avoid importing concrete providers, persistence implementations, or tool implementations

Memory-related core types and contracts are grouped in `src/core/memory.rs`. `Memory` and `InvestigationSessionStore` remain separate contracts because command interactions and planner/executor histories have different data and behavior. The shared project-folder index is defined in `src/core/folder_index.rs`.

This layer is intentionally infrastructure-neutral and is meant to be stable as the project evolves. Investigation snapshots and storage contracts do not prescribe files, JSON, or a database.

### 3. Agent layer
Location: `src/agent`

Responsibilities:

- define workflows such as `NextCmd` and `Investigate`
- build configured agents via `AgentBuilder` (`src/agent/agents/builder.rs`)
- unify external tools (`Capability`) and internal control-plane signals (`AgentSignal`) inside `ActionSpace` (`src/agent/signals/action_space.rs`)
- operate the main reasoning loop (`ReactLoop`) and segmented batch execution engine (`ToolExecutionEngine`, `SignalDispatcher`, `ToolDispatcher`)
- centralize all agent-level role personas, policies, and signal descriptions/guidance in `src/agent/prompts`

Important files:

- `src/agent/workflows/next_cmd.rs`
- `src/agent/workflows/investigator.rs`
- `src/agent/agents/builder.rs`
- `src/agent/signals/mod.rs`, `src/agent/signals/action_space.rs`, `src/agent/signals/final_answer.rs`, `src/agent/signals/scratchpad.rs`, `src/agent/signals/wait_job.rs`
- `src/agent/patterns/react.rs`
- `src/agent/patterns/tool_engine/mod.rs`, `src/agent/patterns/tool_engine/signal_dispatcher.rs`, `src/agent/patterns/tool_engine/tool_dispatcher.rs`, `src/agent/patterns/tool_engine/policy.rs`
- `src/agent/prompts/roles.rs`, `src/agent/prompts/policies.rs`, `src/agent/prompts/builder.rs`

### 4. Persistence layer
Location: `src/persistence`

Responsibilities:

- implement the core memory and investigation-session storage contracts
- contain storage-specific details such as paths, JSON encoding, and atomic writes
- keep investigator history separate from next-command interaction memory

Important files:

- `src/persistence/next_cmd_memory.rs` — next-command interaction memory and registration updates
- `src/persistence/investigation_sessions.rs` — investigator conversation history
- `src/persistence/project_roots.rs` — shared lookup of the nearest registered project root

Both stores use the same project-folder index for root resolution, but keep their contents in separate files/directories. Investigator sessions use the resolved root as their key; if no root is registered, they fall back to the current directory. When registering a parent replaces descendant roots, the index retains those old roots as aliases. The investigator store migrates any existing child sessions into the parent session on load and removes the old files after saving the merged history.

The current implementation uses project-keyed JSON files. The CLI composes these adapters with workflows; replacing the file adapter with a database adapter should not require changes to core types or agent workflows.

Saved user preferences are configuration, not project history, and are deliberately kept outside this persistence layer. The CLI resolves session preferences from `$SMART_TERMINAL_SUGGESTION_DIR/next_cmd_preferences.md` and global preferences from `~/.config/smart-terminal/next_cmd_preferences.md` (or `$XDG_CONFIG_HOME/smart-terminal/next_cmd_preferences.md`). Session preferences take precedence over global preferences. These files are independent of project memory and investigation-session stores.

### 5. Provider layer
Location: `src/providers`

Responsibilities:

- adapter implementations for external LLM providers
- model request/response translation
- provider-specific API handling and error mapping

Current providers:

- `src/providers/groq/*` — Groq client and protocol (built on `openai_compatible`)
- `src/providers/openrouter/*` — OpenRouter client and protocol (built on `openai_compatible`)
- `src/providers/openai_compatible/*` — shared OpenAI-compatible request/response protocol, adapters, and errors
- `src/providers/google/*` — Google Gemini client and protocol

All provider implementations share a codec/client abstraction (`GenericLlmClient<ProviderCodec>`) via `src/providers/client.rs`.

### 6. Tool layer
Location: `src/tools`

Responsibilities:

- provide concrete external capabilities available to agents
- perform actions like shell execution, directory reads, file reads, git inspection, error log inspection, user prompting, and Docker inspection
- keep tool descriptions and supplementary prompt guidance with each concrete tool registration

Examples:

- `src/tools/bash.rs`
- `src/tools/read_dir.rs`
- `src/tools/read_file.rs`
- `src/tools/git_diff.rs`
- `src/tools/last_error.rs`
- `src/tools/ask_user.rs`
- `src/tools/docker.rs`
- prompt guidance is declared directly on tools and/or through the agent prompt builder

Each external tool implements `core::Capability`, while internal control-plane signals (`final_answer`, `update_scratchpad`, `wait_job`) live in `src/agent/signals` and implement `AgentSignal`. `ActionSpace` presents both to the LLM as callable schemas and routes incoming calls to `SignalDispatcher` or `ToolDispatcher`.

Capabilities and signals may also provide optional agent-facing prompt guidance. The prompt builder reads guidance only from actions registered in that agent's `ActionSpace`; this is separate from provider-facing tool metadata. Concrete tools and agent orchestration therefore share only the core contract and do not import each other.

External tools are registered with `define_tool!`, declared in `src/core/capability.rs`. The macro generates the tool struct, typed `run` method, `Capability` implementation, metadata, safety default, and JSON dispatch adapter. It is intentionally limited to two forms: one with a typed argument and one with no arguments.

The typed argument type must implement `schemars::JsonSchema` and `serde::Deserialize`. `define_tool!` derives provider-facing JSON schema through `FlatSchema` and routes incoming JSON through `parse_tool_arguments()`. Null arguments are converted to an empty JSON object, normal serde deserialization is performed, and failures become `ToolError::ArgumentsParsing`. Concrete tools contain only their domain behavior in the macro body. `ToolSafety::Safe` is the default; mark commands or operations that can alter state with `safety = ToolSafety::Mutating`.

For example:

```rust
use super::error::ToolError;
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(JsonSchema, Deserialize, Debug)]
pub struct PackageArgs {
    /// Package name to inspect.
    pub package: String,
}

define_tool! {
    pub struct PackageInfo;
    /// Return package metadata.
    fn package_info(args: PackageArgs) -> Result<String, ToolError> {
        Ok(format!("package: {}", args.package))
    }
}
```

A no-argument tool uses `fn name() -> Result<String, ToolError>` instead. The macro supplies `NoArgs` as its provider-facing schema and ignores JSON arguments during dispatch.

The macro is infrastructure for uniformly shaped tools, not a substitute for `Capability`. Both macro-generated implementations and hand-written implementations are valid `Capability` implementations. Use the macro for normal tools and implement `Capability` manually only when a tool needs behavior that does not fit the two standard dispatch forms.

Each role prompt is a constant composed of selected instruction blocks in `src/agent/prompts/roles.rs`. Reusable policy text and runtime feedback formatters live in `src/agent/prompts/policies.rs`; external tool descriptions and optional guidance are declared with the tool and exposed through `Capability::metadata()` and `Capability::prompt_guidance()`. Available-tool names and descriptions are rendered dynamically from registered action metadata; the final-answer schema is generated from the registered `final_answer` signal's parameter schema.

The `update_scratchpad` signal is registered on the executor agent (`with_scratchpad()`) and its prompt guidance instructs the executor to update the complete summary before completing. Whenever an agent registers at least one external tool, `AgentBuilder` automatically registers the `wait_job` signal (`WaitJobSignal`) so the agent can collect backgrounded tool calls. Google and Groq requests include the current scratchpad state. This provides durable summary state, but conversation-event history is not currently compacted or truncated; implementing compaction must preserve the system prompt, current request, and scratchpad while removing only older history. Do not confuse maintaining a summary with actually compacting history.

Do not duplicate tool inventories, output schemas, or tool guidance in role prompts. Only role-specific objectives and workflow constraints belong in a role's constants. `src/agent/prompts/builder.rs` assembles selected parts in a canonical order. The shared tool-call policy reflects the concurrent background job engine (`JobEngine` / `JobStore` in `src/multithreading/job_pool`); fast tools return inline within the 1-second threshold while slower tools return a pending `Job ID` that the agent can collect later via the exclusive `wait_job` signal. To print fully assembled active prompts, run `cargo test print_complete_active_role_prompts_for_inspection -- --nocapture`. This prompt-preview test builds agents in memory using the CLI's real tool factory; it does not load or modify persisted investigation sessions. When introducing instructions about execution behavior, ensure they describe behavior the runtime actually supports.

### 7. Multithreading & Background Job Engine
Location: `src/multithreading/job_pool`

Responsibilities:

- execute blocking tool calls concurrently on Tokio's blocking thread pool via `JobEngine`
- track in-flight, completed, and failed job states in `JobStore` with read-once eviction (`take_if_finished`)
- allow `ToolDispatcher` to wait up to `TOOL_WAIT_THRESHOLD` (1s) and return a pending `Job ID` if a tool call is still running, so the agent can continue independent investigation steps before calling `wait_job`

#### Known Shutdown Limitation (Orphaned Subprocesses)
At process exit, `src/main.rs` calls `runtime.shutdown_background()` so the CLI returns control to the user's shell immediately without blocking on any uncollected `spawn_blocking` tasks still running in `JobEngine`. However, `JobEngine` is decoupled from OS-level child process management: if an agent finishes a session early (or exits on error) without calling `wait_job` on a still-running external command (e.g., a long-running `bash -c` subprocess), dropping the Tokio runtime detaches the `spawn_blocking` thread without sending `SIGTERM`/`SIGKILL` to the spawned OS child process group. Any such uncollected subprocess will continue running in the OS background until it finishes naturally.

## Runtime flow

The runtime entrypoint is `src/main.rs`.

1. The binary parses the CLI input.
2. `Router::dispatch` matches the command:
   - `next-cmd`
   - `memory`
   - `tune`
   - `investigate`
3. The CLI resolves saved user preferences at startup. `next-cmd` receives the resolved preferences; `tune` edits, displays, or clears the preference files through the CLI configuration layer and then returns.
4. For `next-cmd` and `investigate`, the CLI uses the shared project-root resolver to identify the registered project root. Investigations load planner/executor history from their separate session store; `next-cmd` loads its own interaction memory through its persistence adapter.
5. The `next-cmd` and `investigate` workflows set up one or more agents via `AgentBuilder`.
6. Each agent assembles an `ActionSpace` (combining registered `Capability` tools and `AgentSignal` control signals) and runs `ReactLoop`.
7. The loop:
   - calls the selected LLM
   - receives plan/tool calls
   - partitions calls through `ToolExecutionEngine` into control-plane signals (`SignalDispatcher`) and concurrent background tool jobs (`ToolDispatcher` + `JobEngine`)
   - returns inline outputs for fast tools or pending `Job ID` handles for tools exceeding 1s (collected later via `wait_job`)
   - accepts completion when the agent submits `final_answer` (or structured stop); scratchpad updates are prompt guidance, not a runtime gate
8. The workflow converts the final agent response into user-facing output, and `main.rs` invokes `runtime.shutdown_background()` so the CLI exits without waiting on any uncollected background tasks.

## Command-level behavior

### `next-cmd`

`next-cmd` is designed to predict the next shell command based on:

- current directory or working context
- shell prompt state
- partial input
- prior project memory

This feature is the most lightweight and fast path, and it is the one most directly tied to shell interaction.

Before building the predictor prompt, the CLI resolves saved user preferences with session precedence: non-empty session preferences override global preferences; absent or empty session preferences fall back to the global file. The resolved text is framed with command-only guardrails in the prompt builder and passed only to `next-cmd`; investigation prompts are unaffected. `tune` edits the plain Markdown preference files with the user's editor, while session files live in the private Zsh suggestion directory and are removed with it when the shell exits.

### `investigate`

`investigate` uses a multi-step planning/execution pattern:

- planner agent: reads filesystem and shell context and proposes an investigation plan
- executor agent: runs the plan with tools and returns grounded findings

This makes it useful for questions such as:

- what does this codebase do?
- where is a feature implemented?
- why is a test failing?
- what changed between branches?
- what is currently installed or configured on the machine?

The project main investigation session is resumed by default. The planner and executor have separate serialized `AgentSession` histories, including tool calls, results, and Gemini thought signatures. Each run appends its new question to the existing planner conversation, then appends the new question and plan to the existing executor conversation. Structured output uses a separate temporary session so it does not erase the active transcript. A run from a subdirectory resolves to its registered ancestor root; without a registered root, it uses the current directory. If a parent replaces registered child roots, existing investigator sessions from those child roots are migrated into the parent session. Provider/model switching and migration between incompatible provider transcript formats are not supported.

Use `investigate --one-off "question"` to avoid reading or changing the main session. Use `investigate session clear` to delete it. Each resumed invocation gets a fresh tool-step allowance; historical calls do not consume the new run's budget.

### `memory`

`memory` stores interaction patterns in a project-scoped way so that future command suggestions can use prior behavior without being global across unrelated folders.

`memory init` registers the current directory as a project root. A registered root applies to its subdirectories unless a more specific root is registered. Registering a parent replaces registered descendant roots; their next-command interaction files are removed according to the existing memory behavior, while investigator session history is migrated to the parent-root session by the investigator store.

Typical commands:

- `smart-terminal memory init`
- `smart-terminal memory show`
- `smart-terminal memory clear`
- `smart-terminal memory delete`

### `tune`

`tune` manages saved command-generation preferences without mixing them into project memory. Running `smart-terminal tune` opens the editor for the current integrated Zsh session; `smart-terminal tune -g` edits the global preference file. `show` and `clear` are available as subcommands. The editor saves only text above its scissors divider and writes non-empty preferences atomically.

## Dependency flow

The dependency direction is intentionally layered:

- `cli` is the composition root: it wires provider, persistence adapter, workflows, and commands
- `persistence` depends on `core` contracts; core never depends on persistence or storage infrastructure
- workflows depend on agents, tool capabilities, and core contracts
- agents depend on the core contracts and providers
- providers depend on the generic transport and response codecs
- tools depend on shell and filesystem primitives
- prompt composition is contained in the agent layer; optional tool prompt guidance crosses from tools through a core capability contract

This helps keep concrete implementation choices isolated and easier to replace.

## Extension points

### Adding a new tool

1. Create `src/tools/<tool_name>.rs`.
2. Define a serde-serializable argument struct with `JsonSchema` when the tool accepts arguments. Use `#[serde(deny_unknown_fields)]` only when the provider/model output should reject unknown fields.
3. Register the tool with `define_tool!` and keep the macro body focused on tool behavior.
4. Set `ToolSafety::Mutating` for state-changing operations. The default is `ToolSafety::Safe`.
5. Add concise description doc comments and optional `guidance = "...";` text. Do not duplicate the tool inventory in role prompts.
6. Export the tool from `src/tools/mod.rs`.
7. Register it in `CliToolProvider` in `src/cli/agent_setup.rs` for the workflow(s) that should expose it.
8. Add unit tests for success, argument validation, tool-specific failures, and safety or blocking rules as applicable.
9. Run `cargo test` and the relevant CLI workflow. External tools must not be added to a workflow until their behavior and safety are understood.

### Changing persistence backends

1. Keep the domain snapshot and storage trait in `src/core`.
2. Implement the trait in `src/persistence` (or a future infrastructure adapter module) without importing agent or provider modules.
3. Change only the CLI composition to select the new implementation.
4. Keep serialization round-trips and provider-compatible event mapping covered by tests.

### Adding a provider

1. Add a provider module under `src/providers`
2. Implement the provider interface and response adaptation
3. Wire it into the CLI setup logic
4. Ensure the provider-specific prompt or codec aligns with the existing model contracts

### Adding a new workflow

1. Create a workflow module under `src/agent/workflows`
2. Define the orchestration pattern
3. Add a command in `src/cli/cli.rs`
4. Connect the CLI dispatch and output rendering

## Testing and validation

The repository is Rust-based and should be validated using Cargo commands such as:

```bash
cargo test
cargo run -- --help
```

In practice, the most valuable validation for this application is often end-to-end CLI behavior: verifying the command is routed correctly and the LLM-backed workflow still produces useful output.

## Notes

The codebase has a strong separation between reasoning, environment access, and presentation. That design is the project’s biggest architectural strength: it keeps the shell integration and provider logic independent from the user-facing command flow.
