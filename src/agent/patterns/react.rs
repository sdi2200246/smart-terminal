use crate::agent::prompts::STRUCTURING_SYSTEM_PROMPT;
use crate::agent::{
    Agent, AgentConversationEvent, AgentError, AgentState, ToolExecutionEngine, ToolExecutionPolicy,
};
use crate::core::{
    AgentRequest, AgentResponse, CoreAgentSession, LLMProvider, ProviderError, RejectedToolCall,
    ToolCall, ToolResult,
};
use crate::utils::FlatSchema;

use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone)]
pub struct ReactLoop {
    provider: Arc<dyn LLMProvider>,
    tool_engine: ToolExecutionEngine,
}

impl ReactLoop {
    pub fn new(provider: Arc<dyn LLMProvider>) -> Self {
        Self::new_with_policy(provider, ToolExecutionPolicy::default())
    }

    pub fn new_with_policy(provider: Arc<dyn LLMProvider>, policy: ToolExecutionPolicy) -> Self {
        ReactLoop {
            provider,
            tool_engine: ToolExecutionEngine::new_with_policy(policy),
        }
    }

    #[tracing::instrument(skip(self, agent), fields(loop_kind = "React"))]
    pub async fn run<T>(&mut self, agent: &mut Agent) -> Result<T, AgentError>
    where
        T: FlatSchema + DeserializeOwned,
    {
        agent.hooks.on_loop_start();
        let result = self.run_loop::<T>(agent).await;
        agent.update_state(if result.is_ok() {
            AgentState::Completed
        } else {
            AgentState::Failed
        });
        result
    }

    async fn run_loop<T>(&mut self, agent: &mut Agent) -> Result<T, AgentError>
    where
        T: FlatSchema + DeserializeOwned,
    {
        let stop_args: Value;
        loop {
            if let Some(value) = agent.session.take_final_answer() {
                agent.hooks.on_final_answer();
                return serde_json::from_value::<T>(value)
                    .map_err(|_| AgentError::ScheemaViolation);
            }

            if agent.session.steps_exhausted() {
                agent.hooks.on_loop_exhausted();
                return Err(AgentError::StepsExhausted);
            }

            let notifications = self.tool_engine.take_finished_notifications().await;
            if !notifications.is_empty() {
                agent
                    .session
                    .push_event(AgentConversationEvent::BackgroundToolNotification(format!(
                        "<tasks_notifications>\n{}\n</tasks_notifications>",
                        notifications.join("\n\n")
                    )));
            }

            agent.update_state(AgentState::Thinking);
            let response = match self.call_llm(agent).await? {
                Some(r) => r,
                None => continue,
            };

            if response.is_stop() {
                let call = response
                    .calls()
                    .first()
                    .expect("is_stop guarantees one call");
                agent.hooks.on_tool_received(call);
                stop_args = call.arguments();
                break;
            }

            agent.update_state(AgentState::ExecutingTool);
            self.tool_engine.dispatch_tool_batch(agent, response).await;
        }
        self.structure_output::<T>(&stop_args, agent).await
    }

    async fn call_llm(&mut self, agent: &mut Agent) -> Result<Option<AgentResponse>, AgentError> {
        let schemas = agent.action_space.model_schemas();
        let core_session = CoreAgentSession::from(&agent.session);
        let request = AgentRequest {
            model: &agent.model,
            session: &core_session,
            tools_metadata: &schemas,
        };

        match self.provider.complete(request).await {
            Ok(response) => Ok(Some(response)),
            Err(ProviderError::InvalidToolCall {
                source,
                rejected_call,
            }) => {
                agent.hooks.on_invalid_tool_call(&source.to_string());
                match rejected_call {
                    Some(rejected) => push_rejected_tool_call(agent, rejected),
                    None => push_system_error(agent, &source),
                }
                Ok(None)
            }
            Err(ProviderError::MalformedResponse { source }) => {
                agent.hooks.on_provider_error(&source.to_string());
                push_system_error(agent, &source);
                Ok(None)
            }
            Err(e) => {
                agent.hooks.on_provider_error(&format!("{e:?}"));
                Err(e.into())
            }
        }
    }

    async fn structure_output<T>(
        &mut self,
        stop_args: &Value,
        agent: &mut Agent,
    ) -> Result<T, AgentError>
    where
        T: FlatSchema + DeserializeOwned,
    {
        agent.update_state(AgentState::StructuringOutput);
        let output_session = CoreAgentSession::new()
            .with_system(STRUCTURING_SYSTEM_PROMPT)
            .with_user(stop_args.to_string());

        agent.hooks.on_structuring_start();
        let raw = self
            .provider
            .complete_structured(&output_session, T::schema())
            .await?;
        let response_text = raw.to_string();
        let typed = serde_json::from_value::<T>(raw).expect("Type must always be right");
        agent
            .session
            .push_event(AgentConversationEvent::Assistant(response_text));
        agent.hooks.on_structuring_complete();
        Ok(typed)
    }
}

fn push_rejected_tool_call(agent: &mut Agent, rejected: RejectedToolCall) {
    let call_id = format!("rejected_call_{}", agent.session.events.len());
    agent
        .session
        .push_event(AgentConversationEvent::ToolCalls(vec![ToolCall::new(
            rejected.name.clone(),
            rejected.arguments,
            call_id.clone(),
        )]));
    agent
        .session
        .push_event(AgentConversationEvent::ToolResults(vec![ToolResult::new(
            rejected.name,
            format!(
                "Tool call rejected by provider before execution: {}",
                rejected.reason
            ),
            call_id,
        )]));
}

fn push_system_error(agent: &mut Agent, source: &anyhow::Error) {
    agent
        .session
        .push_event(AgentConversationEvent::System(format!(
            "[ERROR]:{}",
            source
        )));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{AgentBuilder, FinalAnswerSignal, NextCommand, UpdateScratchpadSignal};
    use crate::core::{
        AgentResponse, AgentToolCall, ConversationEvent, Model, ModelName, ToolCall, ToolResult,
    };
    use serde_json::{json, Value};
    use std::sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    };

    #[derive(Clone)]
    struct StructuredCallTracker(Arc<AtomicBool>);

    #[async_trait::async_trait]
    impl LLMProvider for StructuredCallTracker {
        async fn complete(
            &self,
            _request: AgentRequest<'_>,
        ) -> Result<AgentResponse, ProviderError> {
            Ok(AgentResponse::single(AgentToolCall::new(
                "stop".into(),
                String::new(),
                json!({"cmd":"echo done","man":"Print done.","scale":"Full"}),
                None,
            )))
        }

        async fn complete_structured(
            &self,
            session: &CoreAgentSession,
            _schema: Value,
        ) -> Result<Value, ProviderError> {
            self.0.store(
                session
                    .events
                    .iter()
                    .any(|event| matches!(event, ConversationEvent::ToolCalls(_))),
                Ordering::SeqCst,
            );
            Ok(json!({"cmd":"echo done","man":"Print done.","scale":"Full"}))
        }
    }

    #[tokio::test]
    async fn structured_output_does_not_clear_live_session_history() {
        let structured_session_had_tools = Arc::new(AtomicBool::new(false));
        let provider = StructuredCallTracker(structured_session_had_tools.clone());
        let mut runner = ReactLoop::new(Arc::new(provider));

        let prior = CoreAgentSession {
            events: vec![
                ConversationEvent::System("test".into()),
                ConversationEvent::User("original question".into()),
                ConversationEvent::ToolCalls(vec![ToolCall::new(
                    "read_file",
                    json!({"path":"file"}),
                    "call-1",
                )
                .with_thinking_state(Some("provider-signature".into()))]),
                ConversationEvent::ToolResults(vec![ToolResult::new(
                    "read_file",
                    "contents",
                    "call-1",
                )]),
            ],
            scratchpad: None,
        };

        let mut agent = AgentBuilder::base("test", Model::with_default_temp(ModelName::GptOss120B))
            .with_session(Some(prior))
            .with_user_prompt("resumed question")
            .build();
        let saved_history = agent.session.events.clone();

        runner.run::<NextCommand>(&mut agent).await.unwrap();

        assert_eq!(
            &agent.session.events[..saved_history.len()],
            saved_history.as_slice()
        );
        assert!(matches!(
            agent.session.events.last(),
            Some(AgentConversationEvent::Assistant(_))
        ));
        assert!(!structured_session_had_tools.load(Ordering::SeqCst));
    }

    #[derive(Clone, Default)]
    struct StopBeforeScratchpad(Arc<AtomicUsize>);

    #[async_trait::async_trait]
    impl LLMProvider for StopBeforeScratchpad {
        async fn complete(
            &self,
            _request: AgentRequest<'_>,
        ) -> Result<AgentResponse, ProviderError> {
            let call_index = self.0.fetch_add(1, Ordering::SeqCst);
            let call = match call_index {
                0 => AgentToolCall::new(
                    "stop".into(),
                    format!("stop_{call_index}"),
                    json!({"cmd":"echo done","man":"Print done.","scale":"Full"}),
                    None,
                ),
                _ => panic!("unexpected model call"),
            };
            Ok(AgentResponse::single(call))
        }

        async fn complete_structured(
            &self,
            _session: &CoreAgentSession,
            _schema: Value,
        ) -> Result<Value, ProviderError> {
            Ok(json!({"cmd":"echo done","man":"Print done.","scale":"Full"}))
        }
    }

    #[tokio::test]
    async fn structured_stop_is_not_gated_by_scratchpad_updates() {
        let provider = StopBeforeScratchpad::default();
        let calls = provider.0.clone();
        let mut runner = ReactLoop::new(Arc::new(provider));
        let mut agent = AgentBuilder::base("test", Model::with_default_temp(ModelName::GptOss120B))
            .with_signals(vec![Box::new(UpdateScratchpadSignal)])
            .with_user_prompt("request")
            .build();

        runner.run::<NextCommand>(&mut agent).await.unwrap();

        assert!(agent.session.scratchpad.is_none());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[derive(Clone)]
    struct FinalAnswerSignalProvider;

    #[async_trait::async_trait]
    impl LLMProvider for FinalAnswerSignalProvider {
        async fn complete(
            &self,
            _request: AgentRequest<'_>,
        ) -> Result<AgentResponse, ProviderError> {
            Ok(AgentResponse::single(AgentToolCall::new(
                "final_answer".into(),
                "call_fa".into(),
                json!({"cmd":"git status","man":"Check status.","scale":"Full"}),
                None,
            )))
        }

        async fn complete_structured(
            &self,
            _session: &CoreAgentSession,
            _schema: Value,
        ) -> Result<Value, ProviderError> {
            panic!(
                "complete_structured should not be called when final_answer signal finishes loop"
            );
        }
    }

    #[tokio::test]
    async fn final_answer_signal_ends_react_loop_with_value() {
        let mut runner = ReactLoop::new(Arc::new(FinalAnswerSignalProvider));
        let mut agent = AgentBuilder::base("test", Model::with_default_temp(ModelName::GptOss120B))
            .with_signals(vec![Box::new(FinalAnswerSignal::new(NextCommand::schema()))])
            .with_user_prompt("status")
            .build();

        let result: NextCommand = runner.run(&mut agent).await.unwrap();
        assert_eq!(result.cmd, "git status");
        assert_eq!(result.man, "Check status.");
    }

    #[tokio::test]
    async fn invalid_tool_call_with_rejected_call_appends_paired_events() {
        use crate::core::RejectedToolCall;

        struct RejectedCallProvider;
        #[async_trait::async_trait]
    impl LLMProvider for RejectedCallProvider {
            async fn complete(&self, _req: AgentRequest<'_>) -> Result<AgentResponse, ProviderError> {
                Err(ProviderError::InvalidToolCall {
                    source: anyhow::anyhow!("rejected"),
                    rejected_call: Some(RejectedToolCall {
                        name: "json".into(),
                        arguments: json!({"cmd": "ls"}),
                        reason: "tool 'json' not in request.tools".into(),
                    }),
                })
            }

            async fn complete_structured(
                &self,
                _session: &CoreAgentSession,
                _schema: Value,
            ) -> Result<Value, ProviderError> {
                unreachable!()
            }
        }

        let mut runner = ReactLoop::new(Arc::new(RejectedCallProvider));
        let mut agent = AgentBuilder::base("test", Model::with_default_temp(ModelName::GptOss120B))
            .with_user_prompt("status")
            .build();

        let res = runner.call_llm(&mut agent).await.unwrap();
        assert!(res.is_none());

        let len = agent.session.events.len();
        assert!(len >= 2);
        match (&agent.session.events[len - 2], &agent.session.events[len - 1]) {
            (
                AgentConversationEvent::ToolCalls(calls),
                AgentConversationEvent::ToolResults(results),
            ) => {
                assert_eq!(calls.len(), 1);
                assert_eq!(results.len(), 1);
                assert_eq!(calls[0].name, "json");
                assert_eq!(calls[0].arguments, json!({"cmd": "ls"}));
                assert_eq!(calls[0].id, results[0].id);
                assert!(results[0]
                    .result
                    .contains("Tool call rejected by provider before execution"));
                assert!(results[0].result.contains("tool 'json' not in request.tools"));
            }
            other => panic!("Expected paired ToolCalls and ToolResults, got {:?}", other),
        }
    }

    #[tokio::test]
    async fn invalid_tool_call_without_rejected_call_appends_system_fallback() {
        struct UnparseableRejectedProvider;
        #[async_trait::async_trait]
    impl LLMProvider for UnparseableRejectedProvider {
            async fn complete(&self, _req: AgentRequest<'_>) -> Result<AgentResponse, ProviderError> {
                Err(ProviderError::InvalidToolCall {
                    source: anyhow::anyhow!("unparseable"),
                    rejected_call: None,
                })
            }

            async fn complete_structured(
                &self,
                _session: &CoreAgentSession,
                _schema: Value,
            ) -> Result<Value, ProviderError> {
                unreachable!()
            }
        }

        let mut runner = ReactLoop::new(Arc::new(UnparseableRejectedProvider));
        let mut agent = AgentBuilder::base("test", Model::with_default_temp(ModelName::GptOss120B))
            .with_user_prompt("status")
            .build();

        let res = runner.call_llm(&mut agent).await.unwrap();
        assert!(res.is_none());

        match agent.session.events.last() {
            Some(AgentConversationEvent::System(msg)) => {
                assert!(msg.contains("unparseable"));
            }
            other => panic!("Expected System fallback event, got {:?}", other),
        }
    }
}
