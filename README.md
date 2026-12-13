<p align="center">
  <img src="docs/assets/banner_b.png" alt="smart-terminal — your shell, with a brain" width="100%">
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Built_with-Rust-dca282?logo=rust" alt="Built with Rust">
  <img src="https://img.shields.io/badge/Shell-Zsh-4EAA25" alt="Shell: Zsh">
  <img src="https://img.shields.io/badge/Platform-macOS_%7C_Linux-blue" alt="Platform: macOS and Linux">
</p>

<p align="center">
  <strong>Not a chat box that wraps the terminal. A completion layer that respects it.</strong><br />
  Instant Zsh ghost completions and codebase-aware Q&amp;A, built in Rust.
</p>

<p align="center">
  <a href="#features">Features</a> •
  <a href="#quickstart">Quickstart</a> •
  <a href="docs/architecture.md">Architecture</a> •
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

<p align="center">
  <img src="docs/assets/demo2.gif" alt="smart-terminal demo" width="850" />
</p>

---

## Features

### 1. Context-Aware Ghost Completions (`next-cmd`)

Get single- or multiline command suggestions—including shell blocks and here-documents—based on your current directory, recent shell history, and partial input. Nothing runs without your keystroke: accepting a suggestion inserts only the command into your Zsh buffer; its inline `# explanation` stays display-only.

Controls:
- `Ctrl+G` — Fetch a suggestion manually
- `→` or `Ctrl+F` — Accept the suggestion into your command buffer
- `Ctrl+B` — Dismiss the suggestion
- Add `?` to the end of a natural-language request for an automatic suggestion (for example, `kill process on port 3000?`). Toggle auto-suggest with `Alt+A` or `st-auto off`.

**Color-Coded Impact Hints:** Each suggestion includes a quick reversibility estimate, making the potential blast radius easier to judge before accepting.

| Level | Color | Meaning | Example |
|---|---|---|---|
| **Full** | 🟢 | Read-only or fully reversible | `ls`, `grep`, `git log` |
| **Mostly** | 🔵 | Undoable in one step | `git stash`, `git commit` |
| **Partial** | 🟡 | Some effects stick | `mkdir`, `touch`, `git add` |
| **Hard** | 🔴 | Requires manual cleanup | `git switch`, `docker system prune` |
| **Irreversible** | 🟥 | Cannot be undone | `rm -rf`, `git push --force` |

### 2. Grounded Codebase Q&A (`investigate` / `sterm ask`)

Explore unfamiliar codebases, debug failing tests, and inspect git state directly from your shell. `investigate` grounds its answer in your filesystem and shell, then suggests a follow-up ghost command.

```bash
sterm ask "Why is this test failing?"
smart-terminal investigate --one-off "What does this repository do?"
```

https://github.com/user-attachments/assets/5ac577fa-13b1-421b-a1a2-649fb0c95211

### 3. Adapts to Your Repo & Style (`memory` & `tune`)

- **Per-Project Memory:** `smart-terminal memory init` scopes accepted command history to the folder so predictions sharpen over time.
- **Saved User Preferences:** `smart-terminal tune` saves session rules; `smart-terminal tune -g` saves global command-generation preferences in your `$EDITOR`.

## Quickstart

**Prerequisites:** macOS or Linux, **Zsh**, [Rust](https://rustup.rs/), a [Groq API key](https://console.groq.com) for `next-cmd`, and a [Google Gemini API key](https://aistudio.google.com/) for `investigate` / `sterm ask`.

### 1. Install the binary

```bash
git clone https://github.com/sdi2200246/smart-terminal.git
cd smart-terminal
cargo install --path .
```

### 2. Enable the Zsh plugin

Add your API keys and the plugin path to `~/.zshrc`:

```bash
export GROQ_API_KEY="your_groq_api_key"
export GEMINI_API_KEY="your_gemini_api_key"
# Alternatively, GOOGLE_API_KEY is also supported.
source /path/to/smart-terminal/shell/zsh/smart-terminal.plugin.zsh
```

Then load the updated configuration:

```bash
source ~/.zshrc
```

### 3. Try it out

Press `Ctrl+G` on an empty prompt, type `find files modified today?`, or ask `sterm ask "What does this project do?"` to get started.

> **Updating:** From the repository, run `git pull && cargo install --path . --force`, then refresh the current shell with `unset _SMART_TERMINAL_LOADED && source ~/.zshrc`.

## Documentation & Contributing

Contributions, experiments, and bug reports are welcome. We’re especially glad to hear from people interested in helping shape the project and becoming co-maintainers across shells, providers, and tooling.

- [Contributing guide](CONTRIBUTING.md)
- [Architecture](docs/architecture.md)
- [Development guide](docs/development.md)

## Author

Built by **Jason Stefanou** · [jasonstephanou3@gmail.com](mailto:jasonstephanou3@gmail.com)
