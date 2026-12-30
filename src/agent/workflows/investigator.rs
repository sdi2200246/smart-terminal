use std::path::Path;

use crate::agent::{AgentBuilder, AgentError, AgentEvent, Plan, ReactLoop, Report , AgentConversationEvent};
use crate::core::{
    Capability, InvestigationSession, InvestigationSessionStore, Model, ModelName,
};
use crate::utils::FlatSchema;
use serde::Serialize;
use tokio::sync::mpsc::UnboundedSender;

pub trait InvestigatorToolFactory {
    fn planner_tools(&self) -> Vec<Box<dyn Capability>>;
    fn executor_tools(&self) -> Vec<Box<dyn Capability>>;
}

pub struct Investigator<
    'a,
    S: InvestigationSessionStore,
    F: InvestigatorToolFactory,
> {
    runner: ReactLoop,
    store: &'a S,
    factory: F,
    event_stream: Option<UnboundedSender<AgentEvent>>,
    planning: bool,
}

impl<'a, S: InvestigationSessionStore, F: InvestigatorToolFactory>
    Investigator<'a, S, F>
{
    pub fn new(runner: ReactLoop, store: &'a S, factory: F) -> Self {
        Self {
            runner,
            store,
            factory,
            event_stream: None,
            planning: false,
        }
    }

    pub fn with_planning(mut self, planning: bool) -> Self {
        self.planning = planning;
        self
    }

    pub fn with_events_streaming(mut self, tx: UnboundedSender<AgentEvent>) -> Self {
        self.event_stream = Some(tx);
        self
    }

    pub async fn run(
        &mut self,
        question: impl Into<String>,
        cwd: &Path,
        context: &impl Serialize,
    ) -> Result<(Plan, Report), AgentError> {
        let session = self.store.load(cwd)?.unwrap_or_default();
        let (plan, report, updated_session) =
            self.run_with_session(question, session, context).await?;
        self.store.save(cwd, &updated_session)?;
        Ok((plan, report))
    }

    pub async fn run_one_off(
        &mut self,
        question: impl Into<String>,
        context: &impl Serialize,
    ) -> Result<(Plan, Report), AgentError> {
        let (plan, report, _) = self
            .run_with_session(question, InvestigationSession::default(), context)
            .await?;
        Ok((plan, report))
    }

    async fn run_with_session(
        &mut self,
        question: impl Into<String>,
        mut saved_session: InvestigationSession,
        context: &impl Serialize,
    ) -> Result<(Plan, Report, InvestigationSession), AgentError> {
        let question = question.into();

        let (plan, user_prompt, mut planner_agent_opt) = if self.planning {
            let mut planner_agent = AgentBuilder::planner(
                Model::with_default_temp(ModelName::GptOss120B),
                self.factory.planner_tools(),
                Plan::schema(),
            )
            .with_session(saved_session.planner.take())
            .with_user_prompt(format!("Question:\n{}", question))
            .with_events_streaming_opt(self.event_stream.clone())
            .with_context(context)
            .build();

            let plan: Plan = self.runner.run(&mut planner_agent).await?;
            self.notify_plan_ready(&plan);
            let prompt = format!("Question: {}\n\nInvestigation plan:\n{}", question, plan);
            (plan, prompt, Some(planner_agent))
        } else {
            let plan = Plan {
                goal: question.clone(),
                steps: vec![],
            };
            let prompt = format!("Question: {}", question);
            (plan, prompt, None)
        };

        let mut executor_agent = AgentBuilder::executor(
            Model::creative(ModelName::GptOss120B),
            self.factory.executor_tools(),
            Report::schema(),
        )
        .with_session(saved_session.executor.take())
        .with_user_prompt(user_prompt)
        .with_events_streaming_opt(self.event_stream.clone())
        .with_context(context)
        .build();

        let report: Report = self.runner.run(&mut executor_agent).await?;

        if let Some(mut planner_agent) = planner_agent_opt {
            planner_agent
                .session
                .push_event(AgentConversationEvent::User(format!(
                    "Execution report:\n{}",
                    report
                )));

            saved_session.planner = Some(planner_agent.session.into());
        }
        saved_session.executor = Some(executor_agent.session.into());

        Ok((plan, report, saved_session))
    }

    fn notify_plan_ready(&self, plan: &Plan) {
        if let Some(stream) = &self.event_stream {
            if let Err(error) = stream.send(AgentEvent::PlanReady(plan.clone())) {
                tracing::warn!(error = %error, "failed to stream plan");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{
        AgentRequest, AgentResponse, AgentToolCall, ConversationEvent, CoreAgentSession,
        InvestigationSessionStore, PersistenceError, ProviderError, LLMProvider
    };
    use serde_json::{Value, json};
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    struct EmptyToolFactory;

    impl InvestigatorToolFactory for EmptyToolFactory {
        fn planner_tools(&self) -> Vec<Box<dyn Capability>> {
            Vec::new()
        }

        fn executor_tools(&self) -> Vec<Box<dyn Capability>> {
            Vec::new()
        }
    }

    #[derive(Default)]
    struct TestStore {
        session: Mutex<Option<InvestigationSession>>,
        loads: AtomicUsize,
        saves: AtomicUsize,
    }

    impl InvestigationSessionStore for TestStore {
        fn load(&self, _cwd: &Path) -> Result<Option<InvestigationSession>, PersistenceError> {
            self.loads.fetch_add(1, Ordering::SeqCst);
            Ok(self.session.lock().unwrap().clone())
        }

        fn save(
            &self,
            _cwd: &Path,
            session: &InvestigationSession,
        ) -> Result<(), PersistenceError> {
            self.saves.fetch_add(1, Ordering::SeqCst);
            *self.session.lock().unwrap() = Some(session.clone());
            Ok(())
        }

        fn clear(&self, _cwd: &Path) -> Result<(), PersistenceError> {
            *self.session.lock().unwrap() = None;
            Ok(())
        }
    }

    #[derive(Clone)]
    struct SessionCaptureProvider(Arc<Mutex<Vec<Vec<ConversationEvent>>>>);

    #[async_trait::async_trait]
    impl LLMProvider for SessionCaptureProvider {
        async fn complete(
            &self,
            request: AgentRequest<'_>,
        ) -> Result<AgentResponse, ProviderError> {
            self.0.lock().unwrap().push(request.session.events.clone());
            Ok(AgentResponse::single(AgentToolCall::new(
                "stop".into(),
                String::new(),
                json!({"complete":true}),
                None,
            )))
        }

        async fn complete_structured(
            &self,
            _session: &CoreAgentSession,
            schema: Value,
        ) -> Result<Value, ProviderError> {
            if schema["properties"].get("goal").is_some() {
                Ok(json!({"goal":"test goal","steps":[]}))
            } else {
                Ok(json!({
                    "report":"test report",
                    "recommended_command": {
                        "cmd":"echo done",
                        "man":"Print done.",
                        "scale":"Full"
                    }
                }))
            }
        }
    }

    #[tokio::test]
    async fn continues_planner_and_executor_conversations_on_follow_up() {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let runner = ReactLoop::new(std::sync::Arc::new(SessionCaptureProvider(captured.clone())));
        let store = TestStore::default();
        let context = json!({"cwd": "test"});
        let mut investigator = Investigator::new(runner, &store, EmptyToolFactory).with_planning(true);

        let (_, _, saved_session) = investigator
            .run_with_session(
                "first question",
                InvestigationSession::default(),
                &context,
            )
            .await
            .unwrap();
        let (second_plan, _, updated_session) = investigator
            .run_with_session("follow-up question", saved_session, &context)
            .await
            .unwrap();

        assert_eq!(second_plan.goal, "test goal");
        let requests = captured.lock().unwrap();
        assert_eq!(requests.len(), 4);
        for resumed_request in [&requests[2], &requests[3]] {
            assert!(resumed_request
                .iter()
                .any(|event| matches!(event, ConversationEvent::Assistant(_))));
            assert!(resumed_request.iter().any(|event| matches!(
                event,
                ConversationEvent::User(question) if question.contains("follow-up question")
            )));
        }
        assert!(requests[2].iter().any(|event| matches!(
            event,
            ConversationEvent::User(msg)
                if msg.contains("Execution report:")
                    && msg.contains("test report")
                    && msg.contains("echo done")
        )));
        assert!(updated_session.planner.is_some());
        assert!(updated_session.executor.is_some());
    }

    #[tokio::test]
    async fn streams_plan_ready_event_as_soon_as_planner_completes() {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let runner = ReactLoop::new(std::sync::Arc::new(SessionCaptureProvider(captured)));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let store = TestStore::default();
        let context = json!({"cwd": "test"});
        let mut investigator =
            Investigator::new(runner, &store, EmptyToolFactory).with_planning(true).with_events_streaming(tx);

        investigator
            .run_one_off("test question", &context)
            .await
            .unwrap();

        let mut saw_plan_ready = false;
        while let Ok(event) = rx.try_recv() {
            if let AgentEvent::PlanReady(plan) = event {
                assert_eq!(plan.goal, "test goal");
                saw_plan_ready = true;
            }
        }
        assert!(
            saw_plan_ready,
            "expected AgentEvent::PlanReady to be streamed"
        );
    }

    #[tokio::test]
    async fn run_loads_and_persists_follow_up_session() {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let runner = ReactLoop::new(std::sync::Arc::new(SessionCaptureProvider(captured.clone())));
        let store = TestStore::default();
        let tmp = tempfile::TempDir::new().unwrap();
        let context = json!({"cwd": "test"});
        let mut investigator = Investigator::new(runner, &store, EmptyToolFactory).with_planning(true);

        investigator
            .run("first question", tmp.path(), &context)
            .await
            .unwrap();
        investigator
            .run("follow-up question", tmp.path(), &context)
            .await
            .unwrap();

        assert_eq!(store.loads.load(Ordering::SeqCst), 2);
        assert_eq!(store.saves.load(Ordering::SeqCst), 2);
        assert!(
            store
                .session
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|session| session.planner.is_some() && session.executor.is_some())
        );
        let requests = captured.lock().unwrap();
        assert!(requests[2].iter().any(|event| matches!(
            event,
            ConversationEvent::User(question) if question.contains("follow-up question")
        )));
    }

    #[tokio::test]
    async fn one_off_run_does_not_load_or_save_session() {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let runner = ReactLoop::new(std::sync::Arc::new(SessionCaptureProvider(captured)));
        let store = TestStore::default();
        let context = json!({"cwd": "test"});
        let mut investigator = Investigator::new(runner, &store, EmptyToolFactory).with_planning(true);

        investigator
            .run_one_off("one-off question", &context)
            .await
            .unwrap();

        assert_eq!(store.loads.load(Ordering::SeqCst), 0);
        assert_eq!(store.saves.load(Ordering::SeqCst), 0);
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
                source: anyhow::anyhow!("planner failed"),
            })
        }

        async fn complete_structured(
            &self,
            _session: &CoreAgentSession,
            _schema: Value,
        ) -> Result<Value, ProviderError> {
            unreachable!("structured response is not requested after provider failure")
        }
    }

    #[tokio::test]
    async fn failed_run_does_not_save_session() {
        let runner = ReactLoop::new(std::sync::Arc::new(FailingProvider));
        let store = TestStore::default();
        let tmp = tempfile::TempDir::new().unwrap();
        let context = json!({"cwd": "test"});
        let mut investigator = Investigator::new(runner, &store, EmptyToolFactory).with_planning(true);

        assert!(
            investigator
                .run("failing question", tmp.path(), &context)
                .await
                .is_err()
        );
        assert_eq!(store.loads.load(Ordering::SeqCst), 1);
        assert_eq!(store.saves.load(Ordering::SeqCst), 0);
    }

    #[derive(Clone)]
    struct ExecutorFailingProvider;

    #[async_trait::async_trait]
    impl LLMProvider for ExecutorFailingProvider {
        async fn complete(
            &self,
            _request: AgentRequest<'_>,
        ) -> Result<AgentResponse, ProviderError> {
            Ok(AgentResponse::single(AgentToolCall::new(
                "stop".into(),
                String::new(),
                json!({"complete":true}),
                None,
            )))
        }

        async fn complete_structured(
            &self,
            _session: &CoreAgentSession,
            schema: Value,
        ) -> Result<Value, ProviderError> {
            if schema["properties"].get("goal").is_some() {
                Ok(json!({"goal":"test goal","steps":[]}))
            } else {
                Err(ProviderError::Protocol {
                    source: anyhow::anyhow!("executor failed"),
                })
            }
        }
    }

    #[tokio::test]
    async fn executor_failure_does_not_save_session() {
        let runner = ReactLoop::new(std::sync::Arc::new(ExecutorFailingProvider));
        let store = TestStore::default();
        let tmp = tempfile::TempDir::new().unwrap();
        let context = json!({"cwd": "test"});
        let mut investigator = Investigator::new(runner, &store, EmptyToolFactory).with_planning(true);

        assert!(
            investigator
                .run("failing report", tmp.path(), &context)
                .await
                .is_err()
        );
        assert_eq!(store.loads.load(Ordering::SeqCst), 1);
        assert_eq!(store.saves.load(Ordering::SeqCst), 0);
    }
}
