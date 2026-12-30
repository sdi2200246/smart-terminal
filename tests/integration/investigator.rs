use super::TestToolProvider;
use smart_terminal::agent::{Investigator, Plan, ReactLoop, Report};
use smart_terminal::cli::ShellEnv;
use smart_terminal::core::LLMProvider;
use smart_terminal::persistence::FileInvestigationSessionStore;
use smart_terminal::providers::{GoogleClient, GroqClient, NvidiaClient, OpenRouterClient};
use std::path::Path;
use tempfile::TempDir;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::prelude::*;

fn init_test_tracing() {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(true)
                .with_ansi(false)
                .with_test_writer(),
        )
        .with(EnvFilter::new("warn,smart_terminal=debug"))
        .try_init()
        .ok();
}

// Accepts any LLMProvider so we can inject Groq or Google dynamically
async fn run_case<P: LLMProvider + Clone + 'static>(
    label: &str,
    question: &str,
    provider: P,
) -> (Plan, Report) {
    init_test_tracing();
    dotenv::dotenv().ok();

    let tmp = TempDir::new().expect("tempdir");
    let store = FileInvestigationSessionStore::new(tmp.path());
    let cwd = Path::new(".");
    let shell_env = ShellEnv::gather_for(cwd);
    let runner = ReactLoop::new(std::sync::Arc::new(provider));
    let mut workflow = Investigator::new(runner, &store, TestToolProvider);

    let (plan, report) = workflow
        .run(question, cwd, &shell_env)
        .await
        .unwrap_or_else(|e| panic!("[{label}] workflow failed: {:?}", e));

    println!("\n═══ {label} — PLAN ═══");
    println!("goal: {}", plan.goal);
    for (i, step) in plan.steps.iter().enumerate() {
        println!("{}. {}", i + 1, step.action);
        println!("     why: {}", step.rationale);
    }

    println!("\n═══ {label} — REPORT ═══");
    println!("report: {}", report.report);

    assert!(!plan.goal.is_empty(), "[{label}] plan.goal empty");
    assert!(!plan.steps.is_empty(), "[{label}] plan.steps empty");
    assert!(!report.report.is_empty(), "[{label}] report.summary empty");

    (plan, report)
}

#[tokio::test]
#[ignore = "requires GOOGLE_API_KEY"]
async fn project_overview_google() {
    let question = "can you find merges that might played role in the degration of the next_cmd agent , changes from previous merges or current ones";
    let provider = GoogleClient::pooled();
    let (_plan, _report) = run_case("overview_google", question, provider).await;
}

#[tokio::test]
#[ignore = "requires GROQ_API_KEY"]
async fn project_overview_groq() {
    let question = "read project structure and explain the main features of the porject";
    let provider = GroqClient::pooled();
    let (_plan, _report) = run_case("overview_groq", question, provider).await;
}

#[tokio::test]
#[ignore = "requires OPENROUTER_API_KEY"]
async fn project_overview_openrouter() {
    dotenv::dotenv().ok();
    let question = "read project structure and explain the main features of the project";
    let provider = OpenRouterClient::pooled();
    let (_plan, _report) = run_case("overview_openrouter", question, provider).await;
}

#[tokio::test]
#[ignore = "requires NVIDIA_API_KEY"]
async fn project_overview_nvidia() {
    let question = "read project structure and explain the main features of the project";
    let provider = NvidiaClient::pooled();
    let (_plan, _report) = run_case("overview_nvidia", question, provider).await;
}
