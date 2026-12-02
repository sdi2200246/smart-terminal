use serde::Serialize;
use std::env;
use std::path::{Path, PathBuf};

#[derive(Serialize, Debug)]
pub struct ToolVersions {
    zsh: String,
    bash: String,
    awk: String,
    sed: String,
    grep: String,
    find: String,
}

impl ToolVersions {
    pub fn gather() -> Self {
        Self {
            zsh: get_version("zsh", "--version"),
            bash: get_version("bash", "--version"),
            awk: get_version("awk", "--version"),
            sed: get_version("sed", "--version"),
            grep: get_version("grep", "--version"),
            find: get_version("find", "--version"),
        }
    }
}

fn get_version(cmd: &str, flag: &str) -> String {
    std::process::Command::new(cmd)
        .arg(flag)
        .output()
        .ok()
        .and_then(|output| {
            let stdout = String::from_utf8(output.stdout).ok().unwrap_or_default();
            let stderr = String::from_utf8(output.stderr).ok().unwrap_or_default();
            let output = if !stdout.is_empty() { stdout } else { stderr };
            output.lines().next().map(str::to_string)
        })
        .unwrap_or_else(|| "unknown".to_string())
}

#[derive(Serialize, Debug)]
pub struct ShellEnv {
    shell: String,
    shell_tools: ToolVersions,
    os: &'static str,
    cwd: String,
    cwd_contents: Vec<String>,
    history: Vec<String>,
}

impl ShellEnv {
    pub fn gather() -> Self {
        let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        Self::gather_for(&cwd)
    }

    pub fn gather_for(cwd: &Path) -> Self {
        let shell_tools = ToolVersions::gather();
        let shell = env::var("SHELL")
            .ok()
            .and_then(|shell| shell.split('/').next_back().map(str::to_string))
            .unwrap_or_else(|| "unknown".to_string());
        let os = std::env::consts::OS;
        let cwd_str = cwd
            .to_str()
            .map(str::to_string)
            .unwrap_or_else(|| cwd.to_string_lossy().into_owned());

        let mut history = Self::gather_history();
        if history.len() > 10 {
            history.drain(0..history.len() - 10);
        }
        let cwd_contents = std::fs::read_dir(cwd)
            .ok()
            .map(|entries| {
                let mut names: Vec<String> = entries
                    .filter_map(|entry| entry.ok())
                    .map(|entry| {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                            format!("{name}/")
                        } else {
                            name
                        }
                    })
                    .collect();
                names.sort();
                names
            })
            .unwrap_or_default();

        Self {
            shell,
            shell_tools,
            os,
            cwd: cwd_str,
            cwd_contents,
            history,
        }
    }

    fn gather_history() -> Vec<String> {
        env::var("AI_CONTEXT_HISTORY")
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gathers_history_from_environment() {
        unsafe {
            env::set_var("AI_CONTEXT_HISTORY", "ls\ncd src\ncargo build");
        }

        let history = ShellEnv::gather_history();

        assert_eq!(history.len(), 3);
        assert_eq!(history[0], "ls");
    }

    #[test]
    fn gathers_context_for_supplied_working_directory() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("entry"), "").unwrap();

        let context = ShellEnv::gather_for(directory.path());

        assert_eq!(context.cwd, directory.path().to_string_lossy());
        assert_eq!(context.cwd_contents, vec!["entry"]);
    }
}
