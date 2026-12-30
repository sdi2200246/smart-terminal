use crate::agent::ToolPermissionMode;
use clap::{Args, Parser, Subcommand};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CliPermissionMode {
    Manual,
    Auto,
}

impl clap::ValueEnum for CliPermissionMode {
    fn value_variants<'a>() -> &'a [Self] {
        &[Self::Manual, Self::Auto]
    }

    fn to_possible_value(&self) -> Option<clap::builder::PossibleValue> {
        match self {
            Self::Manual => Some(clap::builder::PossibleValue::new("manual")),
            Self::Auto => Some(clap::builder::PossibleValue::new("auto")),
        }
    }
}

impl From<CliPermissionMode> for ToolPermissionMode {
    fn from(value: CliPermissionMode) -> Self {
        match value {
            CliPermissionMode::Manual => ToolPermissionMode::Prompt,
            CliPermissionMode::Auto => ToolPermissionMode::Allow,
        }
    }
}

#[derive(Parser)]
#[command(name = "agent")]
#[command(about = "An AI-powered terminal assistant")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}
#[derive(Subcommand)]
pub enum Commands {
    /// Suggest the next command based on context
    NextCmd(NextCmdArgs),
    /// Manipulate the memory of you assistant
    Memory(MemoryArgs),
    /// Manage saved user preferences for command generation
    Tune(TuneArgs),
    /// Investigate a question about the project or environment
    #[command(visible_alias = "ask")]
    Investigate(InvestigateArgs),
}

#[derive(Args)]
pub struct TuneArgs {
    #[command(subcommand)]
    pub action: Option<TuneAction>,
    #[command(flatten)]
    pub scope: TuneScopeArgs,
}

#[derive(Clone, Copy, Debug, Default, Args)]
pub struct TuneScopeArgs {
    /// Edit or clear saved user preferences for the current terminal session
    #[arg(short = 's', long, global = true, conflicts_with = "global")]
    pub session: bool,
    /// Edit or clear saved global user preferences
    #[arg(short = 'g', long, global = true, conflicts_with = "session")]
    pub global: bool,
}

#[derive(Clone, Copy, Debug, Subcommand)]
pub enum TuneAction {
    /// Open the editor (the default action)
    Edit,
    /// Show active saved user preferences
    Show,
    /// Remove saved user preferences for the selected scope
    Clear,
}

#[derive(Args)]
pub struct NextCmdArgs {
    /// Terminal buffer or a prompt describing the expected command.
    pub buffer: String,
}

#[derive(Args)]
pub struct MemoryArgs {
    #[command(subcommand)]
    pub action: MemoryAction,
}

#[derive(Subcommand)]
pub enum MemoryAction {
    /// Register current directory for memory
    Init,
    /// Unregister and delete memory for current directory
    Delete,
    /// Wipe interactions but keep the folder registered
    Clear,
    /// Print the current folder's stored interactions
    Show,
    /// Mark the most recent matching interaction as accepted/used
    #[command(hide = true)]
    MarkUsed {
        /// The accepted command text to match against stored predictions
        cmd: String,
    },
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, clap::ValueEnum)]
pub enum CliProvider {
    Nvidia,
    Google,
    Groq,
    Openrouter,
}

#[derive(Args)]
pub struct InvestigateArgs {
    /// Investigate once without loading or changing the project's main session
    #[arg(long)]
    pub one_off: bool,
    /// Enable planning phase before executing the investigation
    #[arg(long, default_value_t = false)]
    pub p: bool,
    /// LLM provider to use for the investigation
    #[arg(long, value_enum, default_value_t = CliProvider::Nvidia)]
    pub provider: CliProvider,
    /// Default permission mode for mutating tool calls during this run.
    #[arg(long = "perms", value_enum, default_value_t = CliPermissionMode::Manual)]
    pub tool_permission: CliPermissionMode,
    /// The question to investigate
    pub question: Option<String>,
    #[command(subcommand)]
    pub action: Option<InvestigateAction>,
}

#[derive(Subcommand)]
pub enum InvestigateAction {
    /// Manage the project's main investigation session
    Session(InvestigationSessionArgs),
}

#[derive(Args)]
pub struct InvestigationSessionArgs {
    #[command(subcommand)]
    pub action: InvestigationSessionAction,
}

#[derive(Subcommand)]
pub enum InvestigationSessionAction {
    /// Delete the project's saved investigation session
    Clear,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_one_off_investigation() {
        let cli = Cli::try_parse_from([
            "agent",
            "investigate",
            "--one-off",
            "--perms",
            "auto",
            "question",
        ])
        .unwrap();
        assert!(matches!(
            cli.command,
            Commands::Investigate(InvestigateArgs {
                one_off: true,
                p: false,
                provider: CliProvider::Nvidia,
                tool_permission: CliPermissionMode::Auto,
                question: Some(question),
                action: None,
            }) if question == "question"
        ));
    }

    #[test]
    fn parses_investigation_session_actions() {
        let cli = Cli::try_parse_from([
            "agent",
            "investigate",
            "--perms",
            "manual",
            "session",
            "clear",
        ])
        .unwrap();
        assert!(matches!(
            cli.command,
            Commands::Investigate(InvestigateArgs {
                tool_permission: CliPermissionMode::Manual,
                action: Some(InvestigateAction::Session(InvestigationSessionArgs {
                    action: InvestigationSessionAction::Clear
                })),
                ..
            })
        ));
    }

    #[test]
    fn parses_ask_as_an_investigate_alias() {
        let cli = Cli::try_parse_from(["agent", "ask", "question"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Investigate(InvestigateArgs {
                question: Some(question),
                action: None,
                ..
            }) if question == "question"
        ));
    }

    #[test]
    fn parses_investigate_plan_and_provider_flags() {
        let cli = Cli::try_parse_from([
            "agent",
            "investigate",
            "--p",
            "--provider",
            "google",
            "why did it fail",
        ])
        .unwrap();
        assert!(matches!(
            cli.command,
            Commands::Investigate(InvestigateArgs {
                p: true,
                provider: CliProvider::Google,
                question: Some(question),
                ..
            }) if question == "why did it fail"
        ));
    }

    #[test]
    fn parses_tune_editor_and_scope_options() {
        let cli = Cli::try_parse_from(["agent", "tune", "-g"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Tune(TuneArgs {
                action: None,
                scope: TuneScopeArgs { global: true, .. }
            })
        ));

        let cli = Cli::try_parse_from(["agent", "tune", "edit", "-s"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Tune(TuneArgs {
                action: Some(TuneAction::Edit),
                scope: TuneScopeArgs { session: true, .. }
            })
        ));
    }

    #[test]
    fn parses_tune_show_and_clear_actions() {
        assert!(matches!(
            Cli::try_parse_from(["agent", "tune", "show"])
                .unwrap()
                .command,
            Commands::Tune(TuneArgs {
                action: Some(TuneAction::Show),
                ..
            })
        ));
        assert!(matches!(
            Cli::try_parse_from(["agent", "tune", "clear", "--global"])
                .unwrap()
                .command,
            Commands::Tune(TuneArgs {
                action: Some(TuneAction::Clear),
                scope: TuneScopeArgs { global: true, .. }
            })
        ));
    }

    #[test]
    fn parses_memory_mark_used_action() {
        assert!(matches!(
            Cli::try_parse_from(["agent", "memory", "mark-used", "git status"])
                .unwrap()
                .command,
            Commands::Memory(MemoryArgs {
                action: MemoryAction::MarkUsed { cmd }
            }) if cmd == "git status"
        ));
    }
}
