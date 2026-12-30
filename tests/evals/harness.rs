use smart_terminal::agent::{NextCmd, NextCmdToolFactory, NextCommand, ReactLoop};
use smart_terminal::cli::ShellEnv;
use smart_terminal::core::{
    AgentRequest, AgentResponse, Capability, ConversationEvent, CoreAgentSession, Interaction,
    LLMProvider, Memory, ProviderError, ToolMetaData,
};
use smart_terminal::persistence::NextCmdMemory;
use smart_terminal::providers::GroqClient;
use smart_terminal::tools::{Docker, GitDiffStaged, ReadLastError, ToolError};
use serde_json::Value;
use std::env;
use std::future::Future;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tempfile::{NamedTempFile, TempDir};
use tokio::sync::Mutex as AsyncMutex;

const DEFAULT_ITERATIONS: usize = 3;
const DEFAULT_MIN_PASS_RATE: f64 = 0.66;
const DEFAULT_REQUEST_DELAY_MS: u64 = 2500;
const DEFAULT_REQUEST_TIMEOUT_SECS: u64 = 45;
const DEFAULT_TASK_TIMEOUT_SECS: u64 = 240;
const DEFAULT_RATE_LIMIT_RETRIES: usize = 5;

static REQUEST_GATE: OnceLock<AsyncMutex<Option<Instant>>> = OnceLock::new();
static ENV_LOCK: OnceLock<AsyncMutex<()>> = OnceLock::new();

fn request_gate() -> &'static AsyncMutex<Option<Instant>> {
    REQUEST_GATE.get_or_init(|| AsyncMutex::new(None))
}

fn env_lock() -> &'static AsyncMutex<()> {
    ENV_LOCK.get_or_init(|| AsyncMutex::new(()))
}

fn env_usize(name: &str, default: usize) -> usize {
    env::var(name)
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(default)
}

fn env_u64(name: &str, default: u64) -> u64 {
    env::var(name)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(default)
}

fn env_f64(name: &str, default: f64) -> f64 {
    env::var(name)
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| (0.0..=1.0).contains(v))
        .unwrap_or(default)
}

pub fn eval_iterations() -> usize {
    env_usize("EVAL_ITERATIONS", DEFAULT_ITERATIONS)
}

pub fn eval_min_pass_rate(default: Option<f64>) -> f64 {
    env_f64(
        "EVAL_MIN_PASS_RATE",
        default.unwrap_or(DEFAULT_MIN_PASS_RATE),
    )
}

#[derive(Default, Debug, Clone)]
pub struct ProviderMetrics {
    pub llm_calls: usize,
    pub prompt_chars: usize,
    pub rate_limit_retries: usize,
    pub last_provider_error: Option<String>,
}

/// Wraps `GroqClient` with inter-request pacing, 429 backoff, timeouts, and prompt-size tracking.
#[derive(Clone)]
pub struct EvalGroqClient {
    inner: GroqClient,
    request_delay: Duration,
    request_timeout: Duration,
    max_rate_limit_retries: usize,
    metrics: Arc<Mutex<ProviderMetrics>>,
}

impl EvalGroqClient {
    pub fn new() -> Self {
        Self {
            inner: GroqClient::pooled(),
            request_delay: Duration::from_millis(env_u64(
                "EVAL_REQUEST_DELAY_MS",
                DEFAULT_REQUEST_DELAY_MS,
            )),
            request_timeout: Duration::from_secs(env_u64(
                "EVAL_REQUEST_TIMEOUT_SECS",
                DEFAULT_REQUEST_TIMEOUT_SECS,
            )),
            max_rate_limit_retries: env_usize(
                "EVAL_RATE_LIMIT_RETRIES",
                DEFAULT_RATE_LIMIT_RETRIES,
            ),
            metrics: Arc::new(Mutex::new(ProviderMetrics::default())),
        }
    }

    pub fn metrics_snapshot(&self) -> ProviderMetrics {
        self.metrics.lock().expect("metrics lock").clone()
    }

    pub fn reset_metrics(&self) {
        *self.metrics.lock().expect("metrics lock") = ProviderMetrics::default();
    }

    async fn pace_and_run_once<F, T>(&self, fut: F) -> Result<T, ProviderError>
    where
        F: Future<Output = Result<T, ProviderError>>,
    {
        let mut last_at = request_gate().lock().await;
        if let Some(prev) = *last_at {
            let elapsed = prev.elapsed();
            if elapsed < self.request_delay {
                tokio::time::sleep(self.request_delay - elapsed).await;
            }
        }

        let result = tokio::time::timeout(self.request_timeout, fut).await;
        *last_at = Some(Instant::now());

        match result {
            Ok(inner) => inner,
            Err(_) => Err(ProviderError::Protocol {
                source: anyhow::anyhow!(
                    "Groq request timed out after {}s",
                    self.request_timeout.as_secs()
                ),
            }),
        }
    }

    async fn call_with_backoff<F, Fut, T>(&self, mut make_fut: F) -> Result<T, ProviderError>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<T, ProviderError>>,
    {
        for attempt in 0..=self.max_rate_limit_retries {
            match self.pace_and_run_once(make_fut()).await {
                Ok(res) => return Ok(res),
                Err(err) => {
                    let detail = format_provider_error(&err);
                    if attempt < self.max_rate_limit_retries && is_rate_limit_error(&detail) {
                        let wait = parse_retry_after(&detail)
                            .unwrap_or_else(|| Duration::from_secs(5 * (attempt as u64 + 1)));
                        {
                            let mut m = self.metrics.lock().expect("metrics lock");
                            m.rate_limit_retries += 1;
                        }
                        println!(
                            "    [rate-limit] Groq 429, backing off {:.1}s (retry {}/{})",
                            wait.as_secs_f64(),
                            attempt + 1,
                            self.max_rate_limit_retries
                        );
                        tokio::time::sleep(wait).await;
                        continue;
                    }
                    self.metrics
                        .lock()
                        .expect("metrics lock")
                        .last_provider_error = Some(detail);
                    return Err(err);
                }
            }
        }
        unreachable!()
    }
}

fn format_provider_error(err: &ProviderError) -> String {
    match err {
        ProviderError::TokenLimit { source }
        | ProviderError::InvalidToolCall { source, .. }
        | ProviderError::MalformedResponse { source }
        | ProviderError::Protocol { source } => format!("{err}: {source:#}"),
    }
}

fn is_rate_limit_error(detail: &str) -> bool {
    let lower = detail.to_lowercase();
    lower.contains("429") || lower.contains("rate_limit") || lower.contains("rate limit")
}

/// Parses Groq hints like `"Please try again in 12.34s."` or `"Please try again in 750ms."`.
fn parse_retry_after(detail: &str) -> Option<Duration> {
    let marker = "try again in ";
    let idx = detail.to_lowercase().find(marker)?;
    let rest = &detail[idx + marker.len()..];
    let token: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let val: f64 = token.parse().ok()?;
    let suffix = &rest[token.len()..];
    let base = if suffix.starts_with("ms") {
        Duration::from_millis(val.ceil() as u64)
    } else if suffix.starts_with('m') {
        Duration::from_secs_f64(val * 60.0)
    } else {
        Duration::from_secs_f64(val)
    };
    Some(base + Duration::from_millis(750))
}

#[async_trait::async_trait]
impl LLMProvider for EvalGroqClient {
    async fn complete(&self, request: AgentRequest<'_>) -> Result<AgentResponse, ProviderError> {
        let prompt_chars = count_request_chars(&request);
        {
            let mut m = self.metrics.lock().expect("metrics lock");
            m.llm_calls += 1;
            m.prompt_chars += prompt_chars;
        }
        self.call_with_backoff(|| self.inner.complete(AgentRequest {
            model: request.model,
            session: request.session,
            tools_metadata: request.tools_metadata,
        }))
        .await
    }

    async fn complete_structured(
        &self,
        session: &CoreAgentSession,
        schema: Value,
    ) -> Result<Value, ProviderError> {
        let prompt_chars = count_session_chars(session);
        {
            let mut m = self.metrics.lock().expect("metrics lock");
            m.llm_calls += 1;
            m.prompt_chars += prompt_chars;
        }
        self.call_with_backoff(|| self.inner.complete_structured(session, schema.clone()))
            .await
    }
}

fn count_session_chars(session: &CoreAgentSession) -> usize {
    session
        .events
        .iter()
        .map(|ev| match ev {
            ConversationEvent::System(s)
            | ConversationEvent::User(s)
            | ConversationEvent::Assistant(s) => s.len(),
            ConversationEvent::ToolCalls(calls) => calls
                .iter()
                .map(|c| c.name.len() + c.arguments.to_string().len())
                .sum(),
            ConversationEvent::ToolResults(results) => {
                results.iter().map(|r| r.name.len() + r.result.len()).sum()
            }
        })
        .sum()
}

fn count_request_chars(request: &AgentRequest<'_>) -> usize {
    let session_chars = count_session_chars(request.session);
    let tools_chars: usize = request
        .tools_metadata
        .iter()
        .map(|t| t.name.len() + t.description.len() + t.parameters.to_string().len())
        .sum();
    session_chars + tools_chars
}

/// Optional deterministic tool outputs so evals remain reproducible regardless of local Git state.
#[derive(Clone, Default)]
pub struct ToolFixtures {
    pub git_diff_staged: Option<String>,
    pub last_error: Option<String>,
}

struct RecordingTool<T: Capability> {
    inner: T,
    called_tools: Arc<Mutex<Vec<String>>>,
    fixture_output: Option<String>,
}

impl<T: Capability> Capability for RecordingTool<T> {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn metadata(&self) -> ToolMetaData {
        self.inner.metadata()
    }

    fn prompt_guidance(&self) -> Option<&'static str> {
        self.inner.prompt_guidance()
    }

    fn execute(&self, args: Value) -> Result<String, ToolError> {
        self.called_tools
            .lock()
            .expect("called_tools lock")
            .push(self.inner.name().to_string());

        if let Some(out) = &self.fixture_output {
            return Ok(out.clone());
        }
        self.inner.execute(args)
    }
}

#[derive(Clone)]
pub struct RecordingToolFactory {
    called_tools: Arc<Mutex<Vec<String>>>,
    fixtures: ToolFixtures,
}

impl RecordingToolFactory {
    pub fn new(fixtures: ToolFixtures) -> Self {
        Self {
            called_tools: Arc::new(Mutex::new(Vec::new())),
            fixtures,
        }
    }

    pub fn take_called_tools(&self) -> Vec<String> {
        let mut guard = self.called_tools.lock().expect("called_tools lock");
        std::mem::take(&mut *guard)
    }
}

impl NextCmdToolFactory for RecordingToolFactory {
    fn cmd_predictor_tools(&self) -> Vec<Box<dyn Capability>> {
        vec![
            Box::new(RecordingTool {
                inner: GitDiffStaged,
                called_tools: self.called_tools.clone(),
                fixture_output: self.fixtures.git_diff_staged.clone(),
            }),
            Box::new(RecordingTool {
                inner: Docker,
                called_tools: self.called_tools.clone(),
                fixture_output: None,
            }),
            Box::new(RecordingTool {
                inner: ReadLastError,
                called_tools: self.called_tools.clone(),
                fixture_output: None,
            }),
        ]
    }
}

#[derive(Clone, Default)]
pub struct CmdExpectation {
    /// Every substring here must appear (case-insensitive) in `prediction.cmd`.
    pub all_of: &'static [&'static str],
    /// Each group requires at least one substring (case-insensitive) in `prediction.cmd`.
    pub any_of_groups: &'static [&'static [&'static str]],
    /// None of these substrings (case-insensitive) may appear in `prediction.cmd`.
    pub none_of: &'static [&'static str],
    /// Tools that must be invoked during this step.
    pub expected_tools: &'static [&'static str],
    /// Tools that must NOT be invoked during this step.
    pub forbidden_tools: &'static [&'static str],
}

#[derive(Clone)]
pub struct EvalStep {
    pub input: &'static str,
    pub fixtures: ToolFixtures,
    pub expect: CmdExpectation,
}

pub struct EvalTask {
    pub name: &'static str,
    pub seeded_history: &'static [(&'static str, &'static str)],
    pub steps: Vec<EvalStep>,
    pub min_pass_rate: Option<f64>,
}

pub fn check_step(
    prediction: &NextCommand,
    called_tools: &[String],
    expect: &CmdExpectation,
) -> Result<(), String> {
    if prediction.cmd == "< agent failed >" || prediction.cmd.trim().is_empty() {
        return Err(format!("agent failed or returned empty cmd: {}", prediction.man));
    }
    if prediction.man.trim().is_empty() {
        return Err("prediction.man is empty".into());
    }

    let cmd_lower = prediction.cmd.to_lowercase();

    for needle in expect.all_of {
        if !cmd_lower.contains(&needle.to_lowercase()) {
            return Err(format!(
                "cmd {:?} missing required substring {:?}",
                prediction.cmd, needle
            ));
        }
    }

    for group in expect.any_of_groups {
        let matched = group
            .iter()
            .any(|alt| cmd_lower.contains(&alt.to_lowercase()));
        if !matched {
            return Err(format!(
                "cmd {:?} matched none of expected alternatives {:?}",
                prediction.cmd, group
            ));
        }
    }

    for forbidden in expect.none_of {
        if cmd_lower.contains(&forbidden.to_lowercase()) {
            return Err(format!(
                "cmd {:?} contained forbidden substring {:?}",
                prediction.cmd, forbidden
            ));
        }
    }

    for tool in expect.expected_tools {
        if !called_tools.iter().any(|t| t == tool) {
            return Err(format!(
                "expected tool {:?} was not called (called: {:?})",
                tool, called_tools
            ));
        }
    }

    for tool in expect.forbidden_tools {
        if called_tools.iter().any(|t| t == tool) {
            return Err(format!(
                "forbidden tool {:?} was called (called: {:?})",
                tool, called_tools
            ));
        }
    }

    Ok(())
}

pub async fn run_eval_task(task: EvalTask) {
    dotenv::dotenv().ok();

    let iterations = eval_iterations();
    let min_pass_rate = eval_min_pass_rate(task.min_pass_rate);
    let task_timeout = Duration::from_secs(env_u64(
        "EVAL_TASK_TIMEOUT_SECS",
        DEFAULT_TASK_TIMEOUT_SECS,
    ));

    let client = EvalGroqClient::new();
    let mut passes = 0usize;
    let mut total_llm_calls = 0usize;
    let mut total_prompt_chars = 0usize;
    let mut total_elapsed = Duration::ZERO;
    let mut failure_logs = Vec::new();

    println!(
        "\n▶ Running eval `{}` ({} iterations, min pass rate {:.0}%)",
        task.name,
        iterations,
        min_pass_rate * 100.0
    );

    for iter_idx in 1..=iterations {
        client.reset_metrics();
        let started = Instant::now();

        let iter_result = tokio::time::timeout(task_timeout, run_single_iteration(&task, &client))
            .await
            .unwrap_or_else(|_| Err(format!("iteration timed out after {}s", task_timeout.as_secs())));

        let elapsed = started.elapsed();
        let metrics = client.metrics_snapshot();
        total_elapsed += elapsed;
        total_llm_calls += metrics.llm_calls;
        total_prompt_chars += metrics.prompt_chars;

        match iter_result {
            Ok(step_outputs) => {
                passes += 1;
                println!(
                    "  [iter {iter_idx}/{iterations}] PASS ({:.2}s, {} llm calls, {} prompt chars) -> {}",
                    elapsed.as_secs_f64(),
                    metrics.llm_calls,
                    metrics.prompt_chars,
                    step_outputs.join(" | ")
                );
            }
            Err(err) => {
                println!(
                    "  [iter {iter_idx}/{iterations}] FAIL ({:.2}s, {} llm calls, {} prompt chars) -> {}",
                    elapsed.as_secs_f64(),
                    metrics.llm_calls,
                    metrics.prompt_chars,
                    err
                );
                failure_logs.push(format!("iter {iter_idx}: {err}"));
            }
        }
    }

    let pass_rate = passes as f64 / iterations as f64;
    let avg_calls = total_llm_calls as f64 / iterations as f64;
    let avg_chars = total_prompt_chars as f64 / iterations as f64;
    let avg_secs = total_elapsed.as_secs_f64() / iterations as f64;

    println!(
        "═══ SUMMARY `{}`: {}/{} passed ({:.1}%, required >= {:.1}%) | avg_calls={:.2} | avg_prompt_chars={:.0} | avg_time={:.2}s ═══",
        task.name,
        passes,
        iterations,
        pass_rate * 100.0,
        min_pass_rate * 100.0,
        avg_calls,
        avg_chars,
        avg_secs,
    );

    assert!(
        pass_rate + f64::EPSILON >= min_pass_rate,
        "Eval `{}` failed pass-rate threshold: {}/{} ({:.1}% < {:.1}%).\nFailures:\n{}",
        task.name,
        passes,
        iterations,
        pass_rate * 100.0,
        min_pass_rate * 100.0,
        failure_logs.join("\n")
    );
}

async fn run_single_iteration(
    task: &EvalTask,
    client: &EvalGroqClient,
) -> Result<Vec<String>, String> {
    let tmp = TempDir::new().map_err(|e| format!("tempdir error: {e}"))?;
    let mut memory = NextCmdMemory::new(tmp.path());
    let cwd = env::current_dir().map_err(|e| format!("cwd error: {e}"))?;
    let shell_env = ShellEnv::gather_for(&cwd);
    memory
        .register(&cwd)
        .map_err(|e| format!("register memory error: {e}"))?;

    for (user, cmd) in task.seeded_history {
        memory
            .append(Interaction {
                user_input: (*user).into(),
                predicted_cmd: (*cmd).into(),
                timestamp: 0,
                used: false,
            })
            .map_err(|e| format!("seed history error: {e}"))?;
    }

    let mut step_summaries = Vec::with_capacity(task.steps.len());

    for (step_idx, step) in task.steps.iter().enumerate() {
        let factory = RecordingToolFactory::new(step.fixtures.clone());
        let runner = ReactLoop::new(std::sync::Arc::new(client.clone()));

        let prediction = if let Some(err_content) = &step.fixtures.last_error {
            let _env_guard = env_lock().lock().await;
            let err_file = NamedTempFile::new().map_err(|e| format!("err tempfile error: {e}"))?;
            std::fs::write(err_file.path(), err_content)
                .map_err(|e| format!("write err tempfile error: {e}"))?;
            let prev_err_last = env::var_os("ERR_LAST");
            unsafe {
                env::set_var("ERR_LAST", err_file.path());
            }

            let mut workflow = NextCmd::new(runner, &mut memory, factory.clone());
            let pred = workflow.run(step.input, &cwd, &shell_env).await;

            match prev_err_last {
                Some(prev) => unsafe { env::set_var("ERR_LAST", prev) },
                None => unsafe { env::remove_var("ERR_LAST") },
            }
            pred
        } else {
            let mut workflow = NextCmd::new(runner, &mut memory, factory.clone());
            workflow.run(step.input, &cwd, &shell_env).await
        };

        let called_tools = factory.take_called_tools();
        check_step(&prediction, &called_tools, &step.expect).map_err(|reason| {
            let provider_detail = client
                .metrics_snapshot()
                .last_provider_error
                .map(|e| format!(" | provider_err={e}"))
                .unwrap_or_default();
            format!(
                "step {} ({:?}) failed: {} [cmd={:?}, tools={:?}{}]",
                step_idx + 1,
                step.input,
                reason,
                prediction.cmd,
                called_tools,
                provider_detail
            )
        })?;

        step_summaries.push(format!(
            "s{}: {:?} (tools: {:?})",
            step_idx + 1,
            prediction.cmd,
            called_tools
        ));
    }

    Ok(step_summaries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smart_terminal::agent::Reversibility;

    fn sample_cmd(cmd: &str) -> NextCommand {
        NextCommand {
            cmd: cmd.to_string(),
            man: "sample description".to_string(),
            scale: Reversibility::Full,
        }
    }

    #[test]
    fn check_step_validates_command_and_tools() {
        let expect = CmdExpectation {
            all_of: &["git", "commit"],
            any_of_groups: &[&["-m", "--message"]],
            none_of: &["--amend"],
            expected_tools: &["git_diff_staged"],
            forbidden_tools: &["read_last_error"],
        };

        let ok = check_step(
            &sample_cmd("git commit -m \"add timeout\""),
            &["git_diff_staged".into()],
            &expect,
        );
        assert!(ok.is_ok(), "expected pass, got {ok:?}");

        let missing_tool = check_step(
            &sample_cmd("git commit -m \"add timeout\""),
            &[],
            &expect,
        );
        assert!(missing_tool.is_err());

        let forbidden_tool = check_step(
            &sample_cmd("git commit -m \"add timeout\""),
            &["git_diff_staged".into(), "read_last_error".into()],
            &expect,
        );
        assert!(forbidden_tool.is_err());

        let bad_cmd = check_step(
            &sample_cmd("git commit --amend -m \"oops\""),
            &["git_diff_staged".into()],
            &expect,
        );
        assert!(bad_cmd.is_err());
    }

    #[test]
    fn parses_groq_retry_after_hints() {
        let sec_err = "API request rejected (Status 429 Too Many Requests): Rate limit reached for model `openai/gpt-oss-120b`. Please try again in 12.5s.";
        assert!(is_rate_limit_error(sec_err));
        let wait = parse_retry_after(sec_err).unwrap();
        assert!(wait >= Duration::from_secs(13) && wait <= Duration::from_secs(14));

        let ms_err = "429 Please try again in 400ms.";
        let wait_ms = parse_retry_after(ms_err).unwrap();
        assert_eq!(wait_ms, Duration::from_millis(1150));
    }
}
