use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tempfile::NamedTempFile;

use crate::cli::config::{
    USER_PREFERENCES_FILE_NAME, UserPreferencesSource, global_preferences_path,
};
use crate::cli::{Presenter, RuntimeConfig, TuneAction, TuneArgs};

const SCISSORS_LINE: &str = "# ------------------------ >8 ------------------------";
const EDITOR_TEMPLATE: &str = r#"
# ------------------------ >8 ------------------------
# Do not modify or remove the line above.
# Everything below it will be ignored.
#
# smart-terminal: Saved user preferences for {scope} `next-cmd`
# Saving an empty buffer above the scissors line clears these preferences.
#
# Examples:
#   - Focus on penetration testing and network recon tools (nmap, ffuf, gobuster).
#   - Prefer colorized output flags (e.g., ip -c, grep --color=auto, jq -C) where supported.
"#;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Scope {
    Session,
    Global,
}

impl Scope {
    fn label(self) -> &'static str {
        match self {
            Self::Session => "SESSION",
            Self::Global => "GLOBAL",
        }
    }
}

pub fn run(args: TuneArgs, config: &RuntimeConfig) {
    let result = run_action(args, config);
    if let Err(error) = result {
        Presenter::render_error(error);
        std::process::exit(1);
    }
}

fn run_action(args: TuneArgs, config: &RuntimeConfig) -> Result<(), String> {
    let action = args.action.unwrap_or(TuneAction::Edit);
    let scope = if args.scope.global {
        Scope::Global
    } else {
        Scope::Session
    };

    match action {
        TuneAction::Edit => edit(scope, config),
        TuneAction::Show => show(config),
        TuneAction::Clear => clear(scope, config),
    }
}

fn edit(scope: Scope, config: &RuntimeConfig) -> Result<(), String> {
    let target = target_path(scope, config)?;
    if let Some(parent) = target.parent() {
        if scope == Scope::Global {
            fs::create_dir_all(parent).map_err(|error| {
                format!(
                    "unable to create user preferences directory {}: {error}",
                    parent.display()
                )
            })?;
        }
    }

    let existing = match fs::read_to_string(&target) {
        Ok(content) => content.trim().to_string(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            return Err(format!(
                "unable to read {} user preferences file {}: {error}",
                scope.label(),
                target.display()
            ));
        }
    };

    let mut buffer = NamedTempFile::with_suffix(".md")
        .map_err(|error| format!("unable to create the user preferences editor buffer: {error}"))?;
    write!(
        buffer,
        "{existing}\n\n{}",
        EDITOR_TEMPLATE.replace("{scope}", scope.label())
    )
    .map_err(|error| format!("unable to prepare the user preferences editor buffer: {error}"))?;
    buffer
        .flush()
        .map_err(|error| format!("unable to flush the user preferences editor buffer: {error}"))?;

    let (program, arguments) = editor_command()?;
    let status = Command::new(&program)
        .args(arguments)
        .arg(buffer.path())
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .map_err(|error| format!("unable to start editor `{program}`: {error}"))?;
    if !status.success() {
        return Err(format!(
            "editor exited unsuccessfully ({status}); {scope:?} user preferences were not changed"
        ));
    }

    let contents = fs::read_to_string(buffer.path())
        .map_err(|error| format!("unable to read the edited preferences buffer: {error}"))?;
    let preferences = strip_template(&contents);
    if preferences.is_empty() {
        remove_if_exists(&target)?;
        Presenter::render_user_preferences_cleared(scope.label());
    } else {
        write_atomic(&target, preferences.as_bytes()).map_err(|error| {
            format!(
                "unable to save {} user preferences to {}: {error}",
                scope.label(),
                target.display()
            )
        })?;
        Presenter::render_user_preferences_saved(scope.label(), &target);
    }
    Ok(())
}

fn show(config: &RuntimeConfig) -> Result<(), String> {
    let (label, file) = match config.user_preferences.source {
        UserPreferencesSource::Session => {
            let dir = config.suggestion_dir.as_deref().ok_or_else(|| {
                "session user preferences are active but the session directory is unset".to_string()
            })?;
            (
                "SESSION",
                dir.join(USER_PREFERENCES_FILE_NAME).display().to_string(),
            )
        }
        UserPreferencesSource::Global => (
            "GLOBAL",
            global_preferences_path()
                .map_err(|error| format!("unable to locate global user preferences file: {error}"))?
                .display()
                .to_string(),
        ),
        UserPreferencesSource::None => ("NONE", "(none)".into()),
    };

    Presenter::render_user_preferences_status(
        label,
        &file,
        config.user_preferences.preferences.as_deref(),
    );
    Ok(())
}

fn clear(scope: Scope, config: &RuntimeConfig) -> Result<(), String> {
    let path = target_path(scope, config)?;
    remove_if_exists(&path)?;
    Presenter::render_user_preferences_cleared(scope.label());
    Ok(())
}

fn target_path(scope: Scope, config: &RuntimeConfig) -> Result<PathBuf, String> {
    match scope {
        Scope::Global => global_preferences_path()
            .map_err(|error| format!("unable to locate global user preferences file: {error}")),
        Scope::Session => Ok(session_dir(config)?.join(USER_PREFERENCES_FILE_NAME)),
    }
}

fn session_dir(config: &RuntimeConfig) -> Result<&Path, String> {
    let dir = config.suggestion_dir.as_deref().ok_or_else(|| {
        "session user preferences require an integrated Zsh session; source `smart-terminal.plugin.zsh` or pass `-g` / `--global`.".to_string()
    })?;
    if !dir.is_dir() {
        return Err(format!(
            "session user preferences directory {} does not exist or is not a directory; source `smart-terminal.plugin.zsh` or pass `-g` / `--global`.",
            dir.display()
        ));
    }
    Ok(dir)
}

fn editor_command() -> Result<(String, Vec<String>), String> {
    let command = ["VISUAL", "EDITOR"]
        .iter()
        .find_map(|name| env::var(name).ok().filter(|value| !value.trim().is_empty()))
        .unwrap_or_else(|| "vim".to_string());
    let mut parts = split_command(&command)?;
    if parts.is_empty() {
        return Err("editor command is empty".into());
    }
    let program = parts.remove(0);
    Ok((program, parts))
}

fn split_command(command: &str) -> Result<Vec<String>, String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut escaped = false;
    let mut started = false;

    for character in command.chars() {
        if escaped {
            current.push(character);
            escaped = false;
            started = true;
            continue;
        }
        match (quote, character) {
            (Some('\''), '\'') | (Some('"'), '"') => quote = None,
            (Some('"'), '\\') => escaped = true,
            (Some('\''), _) => current.push(character),
            (Some('"'), _) => current.push(character),
            (Some(_), _) => current.push(character),
            (None, '\\') => {
                escaped = true;
                started = true;
            }
            (None, '\'' | '"') => {
                quote = Some(character);
                started = true;
            }
            (None, character) if character.is_whitespace() => {
                if started {
                    parts.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            (None, _) => {
                current.push(character);
                started = true;
            }
        }
    }

    if escaped || quote.is_some() {
        return Err("editor command contains an unfinished escape or quote".into());
    }
    if started {
        parts.push(current);
    }
    Ok(parts)
}

fn strip_template(contents: &str) -> String {
    contents
        .lines()
        .take_while(|line| *line != SCISSORS_LINE)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn write_atomic(target: &Path, contents: &[u8]) -> io::Result<()> {
    let parent = target.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "target path has no parent directory",
        )
    })?;
    let mut temporary = NamedTempFile::new_in(parent)?;
    temporary.write_all(contents)?;
    temporary.as_file().sync_all()?;
    temporary
        .persist(target)
        .map(|_| ())
        .map_err(|error| error.error)
}

fn remove_if_exists(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("unable to remove {}: {error}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_template_below_scissors_but_preserves_user_markdown() {
        let contents =
            format!("# My command preferences\n\nPrefer `jq -C`.\n{SCISSORS_LINE}\nignored help");
        assert_eq!(
            strip_template(&contents),
            "# My command preferences\n\nPrefer `jq -C`."
        );
    }

    #[test]
    fn editor_command_supports_arguments_and_quoted_whitespace() {
        assert_eq!(
            split_command("code --wait --new-window").unwrap(),
            ["code", "--wait", "--new-window"]
        );
        assert_eq!(
            split_command("nvim -c 'set filetype=markdown'").unwrap(),
            ["nvim", "-c", "set filetype=markdown"]
        );
        assert!(split_command("vim 'unfinished").is_err());
    }

    #[test]
    fn saves_user_preferences_atomically_and_removes_empty_preferences() {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join(USER_PREFERENCES_FILE_NAME);
        write_atomic(&path, b"Prefer jq -C").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "Prefer jq -C");

        remove_if_exists(&path).unwrap();
        assert!(!path.exists());
        remove_if_exists(&path).unwrap();
    }
}
