use crate::agent::{NextCmd, ReactLoop, ToolPermissionMode};
use crate::cli::{CliToolProvider, NextCmdArgs, Presenter, RuntimeConfig, ShellEnv};
use crate::persistence::NextCmdMemory;
use crate::providers::GroqClient;

pub async fn run(args: NextCmdArgs, config: &RuntimeConfig) {
    let mut memory = NextCmdMemory::new(&config.memory_root);
    let shell_env = ShellEnv::gather_for(&config.cwd);

    let provider = GroqClient::pooled();
    let runner = ReactLoop::new_with_policy(std::sync::Arc::new(provider), ToolPermissionMode::Allow.to_policy());

    let prediction = {
        let mut workflow = NextCmd::new(runner, &mut memory, CliToolProvider)
            .with_user_preferences(config.user_preferences.preferences.clone());
        workflow.run(args.buffer, &config.cwd, &shell_env).await
    };
    if let Err(error) = Presenter::render_prediction(&prediction) {
        Presenter::render_error(format!("Failed to write command suggestion: {error}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{NextCommand, Reversibility};

    #[test]
    fn writes_multiline_command_after_metadata() {
        let prediction = NextCommand {
            cmd: "cat <<'EOF'\nhello\nEOF".to_string(),
            man: "Write a small sample\nfile.".to_string(),
            scale: Reversibility::Partial,
        };
        let mut output = Vec::new();

        Presenter::write_prediction(&mut output, &prediction).unwrap();

        assert_eq!(
            String::from_utf8(output).unwrap(),
            "SMART_TERMINAL_NEXT_CMD_V1\nWrite a small sample file.\nPartial\ncat <<'EOF'\nhello\nEOF\n"
        );
    }

    #[test]
    fn writes_agent_error_as_red_comment_metadata() {
        let prediction = NextCommand::faulted("Domain error");
        let mut output = Vec::new();

        Presenter::write_prediction(&mut output, &prediction).unwrap();

        assert_eq!(
            String::from_utf8(output).unwrap(),
            "SMART_TERMINAL_NEXT_CMD_V1\nDomain error\nIrreversible\n< agent failed >\n"
        );
    }
}
