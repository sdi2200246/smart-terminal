use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::agent::{AgentBuilder, NextCommand, ReactLoop};
use crate::core::{Capability, Conversation, Interaction, Memory, Model, ModelName};
use crate::utils::FlatSchema;
use serde::Serialize;

pub trait NextCmdToolFactory {
    fn cmd_predictor_tools(&self) -> Vec<Box<dyn Capability>>;
}

pub struct NextCmd<'a, M: Memory, F: NextCmdToolFactory> {
    runner: ReactLoop,
    memory: &'a mut M,
    factory: F,
    user_preferences: Option<String>,
}

impl<'a, M: Memory, F: NextCmdToolFactory> NextCmd<'a, M, F> {
    pub fn new(runner: ReactLoop, memory: &'a mut M, factory: F) -> Self {
        Self {
            runner,
            memory,
            factory,
            user_preferences: None,
        }
    }

    pub fn with_user_preferences(mut self, preferences: Option<String>) -> Self {
        self.user_preferences = preferences;
        self
    }

    pub async fn run(
        &mut self,
        input: impl Into<String>,
        cwd: &Path,
        context: &impl Serialize,
    ) -> NextCommand {
        let input = input.into();

        let loaded = self.memory.load(cwd).unwrap_or(false);
        let history = if loaded { self.memory.current() } else { None };

        let user_prompt = build_user_prompt(&input, history);

        let mut agent = AgentBuilder::cmd_predictor(
            Model::with_default_temp(ModelName::GptOss120B),
            self.factory.cmd_predictor_tools(),
            NextCommand::schema(),
        )
        .with_user_preferences(self.user_preferences.clone())
        .with_context(context)
        .with_user_prompt(user_prompt)
        .build();

        let prediction: NextCommand = match self.runner.run(&mut agent).await {
            Ok(prediction) => prediction,
            Err(error) => {
                tracing::warn!(error = %error, "next-cmd agent failed");
                return NextCommand::faulted(error);
            }
        };

        if loaded {
            let entry = Interaction {
                user_input: input.clone(),
                predicted_cmd: prediction.cmd.clone(),
                timestamp: now_secs(),
                used: false,
            };
            if let Err(e) = self.memory.append(entry) {
                tracing::warn!(error = %e, "failed to persist interaction");
            }
        }

        prediction
    }
}

fn build_user_prompt(input: &str, history: Option<&Conversation>) -> String {
    let mut out = String::new();
    if let Some(conv) = history {
        if !conv.interactions.is_empty() {
            out.push_str("Recent interactions in this project (most recent last):\n");
            for entry in &conv.interactions {
                let status = if entry.used { "used" } else { "not used" };
                out.push_str(&format!(
                    "  user: {}\n  cmd:  {} [{status}]\n",
                    entry.user_input.trim(),
                    entry.predicted_cmd
                ));
            }
            out.push('\n');
        }
    }
    out.push_str("User input:\n");
    out.push_str(input);
    out
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{
        AgentRequest, AgentResponse, AgentToolCall, ConversationEvent, CoreAgentSession,
        ProviderError,LLMProvider
    };
    use crate::persistence::NextCmdMemory;
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};
    use tempfile::TempDir;

    // --- Mocks ---

    struct MockToolFactory;

    impl NextCmdToolFactory for MockToolFactory {
        fn cmd_predictor_tools(&self) -> Vec<Box<dyn Capability>> {
            Vec::new()
        }
    }

    #[derive(Clone)]
    struct MockProvider {
        captured: Arc<Mutex<Vec<String>>>,
        canned_cmd: String,
    }

    impl MockProvider {
        fn new(cmd: impl Into<String>) -> (Self, Arc<Mutex<Vec<String>>>) {
            let captured = Arc::new(Mutex::new(Vec::new()));
            (
                Self {
                    captured: captured.clone(),
                    canned_cmd: cmd.into(),
                },
                captured,
            )
        }
    }

    #[async_trait::async_trait]
    impl LLMProvider for MockProvider {
        async fn complete(
            &self,
            request: AgentRequest<'_>,
        ) -> Result<AgentResponse, ProviderError> {
            let last_user = request
                .session
                .events
                .iter()
                .rev()
                .find_map(|e| match e {
                    ConversationEvent::User(s) => Some(s.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            self.captured.lock().unwrap().push(last_user);
            Ok(AgentResponse::single(AgentToolCall::new(
                "stop".into(),
                "".into(),
                Value::String("done".into()),
                None,
            )))
        }

        async fn complete_structured(
            &self,
            _session: &CoreAgentSession,
            _schema: Value,
        ) -> Result<Value, ProviderError> {
            Ok(json!({
                "cmd": self.canned_cmd,
                "man": "test prediction",
                "scale": "Full",
            }))
        }
    }

    fn seed_interaction(input: &str, cmd: &str, used: bool) -> Interaction {
        Interaction {
            user_input: input.into(),
            predicted_cmd: cmd.into(),
            timestamp: 0,
            used,
        }
    }

    // --- Tests ---

    #[tokio::test]
    async fn runs_without_registered_memory() {
        let tmp = TempDir::new().unwrap();
        let cwd = tmp.path();
        let context = serde_json::json!({"cwd": cwd});
        let mut memory = NextCmdMemory::new(tmp.path());

        let (provider, _captured) = MockProvider::new("ls -la");
        let runner = ReactLoop::new(std::sync::Arc::new(provider));

        let mut workflow = NextCmd::new(runner, &mut memory, MockToolFactory);
        let result = workflow.run("list files", cwd, &context).await;

        assert_eq!(result.cmd, "ls -la");
        assert!(
            memory.current().is_none(),
            "unregistered cwd should not load a conversation"
        );
    }

    #[tokio::test]
    async fn appends_interaction_when_registered() {
        let tmp = TempDir::new().unwrap();
        let mut memory = NextCmdMemory::new(tmp.path());
        let cwd = tmp.path();
        let context = serde_json::json!({"cwd": cwd});
        memory.register(cwd).unwrap();

        let (provider, _) = MockProvider::new("git status");
        let runner = ReactLoop::new(std::sync::Arc::new(provider));

        {
            let mut workflow = NextCmd::new(runner, &mut memory, MockToolFactory);
            workflow.run("git st", cwd, &context).await;
        }

        let conv = memory.current().expect("conversation loaded");
        assert_eq!(conv.interactions.len(), 1);
        assert_eq!(conv.interactions[0].user_input, "git st");
        assert_eq!(conv.interactions[0].predicted_cmd, "git status");
    }

    #[tokio::test]
    async fn prior_interactions_appear_in_prompt() {
        let tmp = TempDir::new().unwrap();
        let mut memory = NextCmdMemory::new(tmp.path());
        let cwd = tmp.path();
        let context = serde_json::json!({"cwd": cwd});
        memory.register(cwd).unwrap();
        memory
            .append(seed_interaction("git st", "git status", true))
            .unwrap();
        memory
            .append(seed_interaction("commit changes", "git commit -m \"wip\"", false))
            .unwrap();

        let (provider, captured) = MockProvider::new("git diff");
        let runner = ReactLoop::new(std::sync::Arc::new(provider));

        {
            let mut workflow = NextCmd::new(runner, &mut memory, MockToolFactory);
            workflow.run("git df", cwd, &context).await;
        }

        let prompt = captured.lock().unwrap()[0].clone();
        assert!(
            prompt.contains("git status [used]"),
            "used prior cmd tag missing from prompt:\n{prompt}"
        );
        assert!(
            prompt.contains("git commit -m \"wip\" [not used]"),
            "not used prior cmd tag missing from prompt:\n{prompt}"
        );
        assert!(
            prompt.contains("git df"),
            "current input missing from prompt:\n{prompt}"
        );
    }

    #[tokio::test]
    async fn append_persists_across_workflow_invocations() {
        let tmp = TempDir::new().unwrap();
        let memory_root = tmp.path().to_path_buf();
        let cwd = tmp.path();
        let context = serde_json::json!({"cwd": cwd});

        {
            let mut memory = NextCmdMemory::new(&memory_root);
            memory.register(cwd).unwrap();
            let (provider, _) = MockProvider::new("ls");
            let runner = ReactLoop::new(std::sync::Arc::new(provider));

            let mut workflow = NextCmd::new(runner, &mut memory, MockToolFactory);
            workflow.run("show files", cwd, &context).await;
        }

        let mut memory = NextCmdMemory::new(&memory_root);
        assert!(memory.load(cwd).unwrap());
        let conv = memory.current().unwrap();
        assert_eq!(conv.interactions.len(), 1);
        assert_eq!(conv.interactions[0].predicted_cmd, "ls");
    }

    #[derive(Clone)]
    struct FailingProvider;

    #[async_trait::async_trait]
    impl LLMProvider for FailingProvider {
        async fn complete(
            &self,
            _request: AgentRequest<'_>,
        ) -> Result<AgentResponse, ProviderError> {
            Err(ProviderError::Protocol {
                source: anyhow::anyhow!("boom"),
            })
        }

        async fn complete_structured(
            &self,
            _session: &CoreAgentSession,
            _schema: Value,
        ) -> Result<Value, ProviderError> {
            unreachable!("not called when complete fails")
        }
    }

    #[tokio::test]
    async fn returns_faulted_command_without_persisting_on_error() {
        let tmp = TempDir::new().unwrap();
        let mut memory = NextCmdMemory::new(tmp.path());
        let cwd = tmp.path();
        let context = serde_json::json!({"cwd": cwd});
        memory.register(cwd).unwrap();

        let runner = ReactLoop::new(std::sync::Arc::new(FailingProvider));
        let result = {
            let mut workflow = NextCmd::new(runner, &mut memory, MockToolFactory);
            workflow.run("git status", cwd, &context).await
        };

        assert_eq!(result.cmd, "< agent failed >");
        assert_eq!(result.man, "Domain error");
        assert!(matches!(
            result.scale,
            crate::agent::Reversibility::Irreversible
        ));
        assert!(
            memory.current().unwrap().interactions.is_empty(),
            "failed run should not persist an interaction"
        );
    }
}
