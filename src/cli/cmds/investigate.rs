use std::io;
use std::path::Path;

use crate::agent::{
    AgentError, AgentEvent, Investigator, Plan, ReactLoop, Report, ToolPermissionMode,
};
use crate::cli::{
    CliToolProvider, InvestigateAction, InvestigateArgs, InvestigationSessionAction, Presenter,
    RuntimeConfig, ShellEnv, write_recommendation,
};
use crate::core::InvestigationSessionStore;
use crate::persistence::FileInvestigationSessionStore;
use crate::cli::cli::CliProvider;
use crate::providers::{GoogleClient, GroqClient, NvidiaClient, OpenRouterClient};
use tokio::sync::mpsc::UnboundedSender;

enum RunError {
    Agent(AgentError),
    CtrlC(io::Error),
}

pub async fn run(args: InvestigateArgs, config: &RuntimeConfig) {
    let store = FileInvestigationSessionStore::for_project_memory_root(&config.memory_root);

    if let Some(InvestigateAction::Session(session_args)) = args.action {
        match session_args.action {
            InvestigationSessionAction::Clear => {
                if let Err(error) = store.clear(&config.cwd) {
                    Presenter::render_error(format!(
                        "Failed to clear investigation session: {error}"
                    ));
                    std::process::exit(1);
                }
                Presenter::render_session_cleared(&config.cwd);
            }
        }
        return;
    }

    let Some(question) = args.question else {
        Presenter::render_error(
            "Provide an investigation question, or use `investigate session clear`.",
        );
        std::process::exit(2);
    };

    let shell_env = ShellEnv::gather_for(&config.cwd);
    let outcome = run_workflow(
        &question,
        &config.cwd,
        &shell_env,
        &store,
        args.one_off,
        args.p,
        args.provider,
        args.tool_permission.into(),
    )
    .await;

    match outcome {
        Ok(Some((_plan, report))) => {
            present_result(&report, config.suggestion_dir.as_deref());
        }
        Ok(None) => {
            Presenter::render_cancelled("Investigation cancelled");
            std::process::exit(130);
        }
        Err(RunError::Agent(error)) => {
            Presenter::render_error(format!("Investigation failed: {error:?}"));
            std::process::exit(1);
        }
        Err(RunError::CtrlC(error)) => {
            Presenter::render_error(format!("Failed to listen for Ctrl+C: {error}"));
            std::process::exit(1);
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_workflow(
    question: &str,
    cwd: &Path,
    shell_env: &ShellEnv,
    store: &FileInvestigationSessionStore,
    one_off: bool,
    plan: bool,
    provider_choice: CliProvider,
    permission_mode: ToolPermissionMode,
) -> Result<Option<(Plan, Report)>, RunError> {
    let (presenter, tx) = Presenter::new();
    let handle = presenter.spawn();
    let outcome = invoke_workflow(
        question,
        cwd,
        shell_env,
        store,
        one_off,
        plan,
        provider_choice,
        tx.clone(),
        permission_mode,
    )
    .await;
    drop(tx);

    if let Err(error) = handle.await {
        Presenter::render_error(format!("Presenter task failed: {error}"));
    }

    outcome
}

#[allow(clippy::too_many_arguments)]
async fn invoke_workflow(
    question: &str,
    cwd: &Path,
    shell_env: &ShellEnv,
    store: &FileInvestigationSessionStore,
    one_off: bool,
    plan: bool,
    provider_choice: CliProvider,
    tx: UnboundedSender<AgentEvent>,
    permission_mode: ToolPermissionMode,
) -> Result<Option<(Plan, Report)>, RunError> {
    let provider: std::sync::Arc<dyn crate::core::LLMProvider> = match provider_choice {
        CliProvider::Nvidia => std::sync::Arc::new(NvidiaClient::pooled()),
        CliProvider::Google => std::sync::Arc::new(GoogleClient::pooled()),
        CliProvider::Groq => std::sync::Arc::new(GroqClient::pooled()),
        CliProvider::Openrouter => std::sync::Arc::new(OpenRouterClient::pooled()),
    };
    let runner = ReactLoop::new_with_policy(provider, permission_mode.to_policy());
    let mut workflow = Investigator::new(runner, store, CliToolProvider)
        .with_planning(plan)
        .with_events_streaming(tx);
    let run = async {
        if one_off {
            workflow.run_one_off(question, shell_env).await
        } else {
            workflow.run(question, cwd, shell_env).await
        }
    };
    tokio::select! {
        result = run => {
            result.map(Some).map_err(RunError::Agent)
        }
        signal = tokio::signal::ctrl_c() => {
            signal.map(|()| None).map_err(RunError::CtrlC)
        }
    }
}



fn present_result(report: &Report, suggestion_dir: Option<&Path>) {
    let handed_to_shell = suggestion_dir
        .map(|directory| write_recommendation(directory, &report.recommended_command))
        .transpose();
    let show_recommendation = match handed_to_shell {
        Ok(Some(())) => false,
        Ok(None) => true,
        Err(error) => {
            Presenter::render_error(format!("Failed to hand recommendation to zsh: {error}"));
            true
        }
    };
    Presenter::render_investigation_result(report, show_recommendation);
}
