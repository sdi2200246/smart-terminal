use super::error::ToolError;
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[cfg(test)]
use crate::core::Capability;

const MAX_ALIASES: usize = 60;

#[derive(JsonSchema, Deserialize, Debug, Default)]
pub struct ShellAliasesArgs {
    /// Optional substring filter (matches alias name or command).
    #[serde(default)]
    pub query: Option<String>,
}

define_tool! {
    pub struct ShellAliases;
    guidance = "Call when the user uses an unfamiliar shorthand or asks about their personal shell aliases. Pass `query` to narrow down.";
    /// Returns the user's personal shell aliases from ~/.zshrc and ~/.bashrc.
    fn shell_aliases(args: ShellAliasesArgs) -> Result<String, ToolError> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or_else(|| ToolError::ToolExecution {
                source: anyhow::anyhow!("HOME not set"),
            })?;

        let mut aliases = BTreeMap::new();
        for file in [".bashrc", ".zshrc"] {
            if let Ok(text) = std::fs::read_to_string(home.join(file)) {
                parse_aliases(&text, &mut aliases);
            }
        }

        let needle = args
            .query
            .as_deref()
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(str::to_lowercase);

        let lines: Vec<String> = aliases
            .into_iter()
            .filter(|(k, v)| match &needle {
                Some(q) => k.to_lowercase().contains(q) || v.to_lowercase().contains(q),
                None => true,
            })
            .map(|(k, v)| format!("{k}={v}"))
            .collect();

        if lines.is_empty() {
            return Ok("no aliases found".to_string());
        }

        let total = lines.len();
        let cap = if needle.is_some() { total } else { MAX_ALIASES };
        let mut out = lines.into_iter().take(cap).collect::<Vec<_>>().join("\n");

        if total > cap {
            out.push_str(&format!("\n... ({cap}/{total}; pass query to filter)"));
        }

        Ok(out)
    }
}

fn parse_aliases(text: &str, out: &mut BTreeMap<String, String>) {
    for raw in text.lines() {
        let line = raw.trim();
        let Some(rest) = line.strip_prefix("alias ") else {
            continue;
        };
        let Some((name, cmd)) = rest.split_once('=') else {
            continue;
        };
        let name = name.trim().trim_start_matches("-g ").trim();
        let cmd = cmd.trim().trim_matches(|c| c == '\'' || c == '"');
        if !name.is_empty() && !cmd.is_empty() {
            out.insert(name.to_string(), cmd.to_string());
        }
    }
}

#[test]
    fn test_inspect_aliases_output() {
        let dir = std::env::temp_dir().join(format!("shell_aliases_inspect_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let zshrc = r#"
# Dev shortcuts
alias g='git'
alias gs='git status -sb'
alias gl='git log --oneline -n 15'
alias dc='docker compose'
alias dcu='docker compose up -d'
alias k='kubectl'
alias kgp='kubectl get pods'
alias pn='pnpm'
alias ct='cargo test -- --nocapture'
alias cr='cargo run'
alias -g G='| grep -i'
# alias old='echo nope'
"#;
        let bashrc = r#"
alias ll='ls -la'
alias gs='git status' # overridden by .zshrc
alias tf='terraform'
"#;
        std::fs::write(dir.join(".bashrc"), bashrc).unwrap();
        std::fs::write(dir.join(".zshrc"), zshrc).unwrap();

        let mut aliases = BTreeMap::new();
        for file in [".bashrc", ".zshrc"] {
            if let Ok(text) = std::fs::read_to_string(dir.join(file)) {
                parse_aliases(&text, &mut aliases);
            }
        }

        let out = aliases
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("\n");

        println!("\n{out}\n");
        assert!(out.contains("gs=git status -sb"));
        assert!(out.contains("ct=cargo test -- --nocapture"));
        assert!(!out.contains("old="));

        let _ = std::fs::remove_dir_all(&dir);
    }


#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_inspect_live_aliases() {
        let out = ShellAliases.execute(json!({})).unwrap();
        println!("\n{out}\n");
    }
}