mod agent_setup;
mod cli;
pub mod cmds;
mod config;
mod entrypoint;
mod presenters;
mod shell_env;
mod suggestion_handoff;

pub use agent_setup::CliToolProvider;
pub use cli::{
    Cli, CliPermissionMode, Commands, InvestigateAction, InvestigateArgs,
    InvestigationSessionAction, InvestigationSessionArgs, MemoryAction, MemoryArgs, NextCmdArgs,
    TuneAction, TuneArgs, TuneScopeArgs,
};
pub use config::RuntimeConfig;
pub use entrypoint::run;
pub use presenters::Presenter;
pub use shell_env::{ShellEnv, ToolVersions};
pub use suggestion_handoff::write_recommendation;
