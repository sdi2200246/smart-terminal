use crate::core::{ConversationEvent, CoreAgentSession, Scratchpad, ToolCall, ToolResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const DEFAULT_STEPS: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum AgentConversationEvent {
    System(String),
    User(String),
    BackgroundToolNotification(String),
    Assistant(String),
    ToolCalls(Vec<ToolCall>),
    ToolResults(Vec<ToolResult>),
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSession {
    pub events: Vec<AgentConversationEvent>,
    pub steps: usize,
    pub final_answer: Option<Value>,
    pub scratchpad: Option<Scratchpad>,
}

impl AgentSession {
    pub fn builder() -> SessionBuilder {
        SessionBuilder::new()
    }

    pub fn with_steps(mut self, steps: usize) -> Self {
        self.steps = steps;
        self
    }

    pub fn replace_initial_system_prompt(&mut self, message: impl Into<String>) {
        let message = message.into();
        match self.events.first_mut() {
            Some(AgentConversationEvent::System(existing)) => *existing = message,
            _ => self
                .events
                .insert(0, AgentConversationEvent::System(message)),
        }
    }

    pub fn push_event(&mut self, event: AgentConversationEvent) {
        match &event {
            AgentConversationEvent::ToolCalls(calls) => {
                debug_assert!(!calls.is_empty(), "empty tool call batch");
            }
            AgentConversationEvent::ToolResults(results) => {
                debug_assert_eq!(
                    self.pending_call_count(),
                    Some(results.len()),
                    "tool results must pair 1:1 with the preceding call batch"
                );
            }
            _ => {}
        }
        self.events.push(event);
    }

    fn pending_call_count(&self) -> Option<usize> {
        match self.events.last() {
            Some(AgentConversationEvent::ToolCalls(calls)) => Some(calls.len()),
            _ => None,
        }
    }

    fn current_steps(&self) -> usize {
        let start = self
            .events
            .iter()
            .rposition(|event| matches!(event, AgentConversationEvent::User(_)))
            .map_or(0, |index| index + 1);
        self.events[start..]
            .iter()
            .filter(|e| matches!(e, AgentConversationEvent::ToolCalls(_)))
            .count()
    }

    pub fn steps_exhausted(&self) -> bool {
        self.current_steps() >= self.steps
    }

    pub fn events(&self) -> &[AgentConversationEvent] {
        &self.events
    }

    pub fn set_final_answer(&mut self, value: Value) {
        self.final_answer = Some(value);
    }

    pub fn take_final_answer(&mut self) -> Option<Value> {
        self.final_answer.take()
    }

    pub fn update_scratchpad(&mut self, new: Scratchpad) {
        self.scratchpad = Some(new);
    }
}
impl From<AgentConversationEvent> for ConversationEvent {
    fn from(event: AgentConversationEvent) -> Self {
        match event {
            AgentConversationEvent::System(message) => ConversationEvent::System(message),
            AgentConversationEvent::User(message) => ConversationEvent::User(message),
            AgentConversationEvent::BackgroundToolNotification(message) => {
                ConversationEvent::User(message)
            }
            AgentConversationEvent::Assistant(message) => ConversationEvent::Assistant(message),
            AgentConversationEvent::ToolCalls(calls) => ConversationEvent::ToolCalls(calls),
            AgentConversationEvent::ToolResults(results) => ConversationEvent::ToolResults(results),
        }
    }
}

impl From<ConversationEvent> for AgentConversationEvent {
    fn from(event: ConversationEvent) -> Self {
        match event {
            ConversationEvent::System(message) => AgentConversationEvent::System(message),
            ConversationEvent::User(message) => AgentConversationEvent::User(message),
            ConversationEvent::Assistant(message) => AgentConversationEvent::Assistant(message),
            ConversationEvent::ToolCalls(calls) => AgentConversationEvent::ToolCalls(calls),
            ConversationEvent::ToolResults(results) => AgentConversationEvent::ToolResults(results),
        }
    }
}
impl From<CoreAgentSession> for AgentSession {
    fn from(core: CoreAgentSession) -> Self {
        Self {
            events: core.events.into_iter().map(Into::into).collect(),
            steps: DEFAULT_STEPS,
            final_answer: None,
            scratchpad: core.scratchpad,
        }
    }
}

impl From<&AgentSession> for CoreAgentSession {
    fn from(session: &AgentSession) -> Self {
        Self {
            events: session.events.iter().cloned().map(Into::into).collect(),
            scratchpad: session.scratchpad.clone(),
        }
    }
}

impl From<AgentSession> for CoreAgentSession {
    fn from(session: AgentSession) -> Self {
        Self {
            events: session.events.into_iter().map(Into::into).collect(),
            scratchpad: session.scratchpad,
        }
    }
}

pub struct SessionBuilder {
    events: Vec<AgentConversationEvent>,
    steps: usize,
}

impl SessionBuilder {
    fn new() -> Self {
        Self {
            events: vec![],
            steps: DEFAULT_STEPS,
        }
    }

    pub fn system(mut self, message: impl Into<String>) -> Self {
        self.events
            .push(AgentConversationEvent::System(message.into()));
        self
    }

    pub fn user(mut self, message: impl Into<String>) -> Self {
        self.events
            .push(AgentConversationEvent::User(message.into()));
        self
    }

    pub fn formatted_context(mut self, json: impl Into<String>) -> Self {
        self.events.push(AgentConversationEvent::System(format!(
            "Context:\n{}",
            json.into()
        )));
        self
    }

    pub fn steps(mut self, steps: usize) -> Self {
        self.steps = steps;
        self
    }

    pub fn build(self) -> AgentSession {
        AgentSession {
            events: self.events,
            steps: self.steps,
            final_answer: None,
            scratchpad: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_initial_system_prompt_preserves_the_rest_of_the_transcript() {
        let mut session = AgentSession::builder()
            .system("old prompt")
            .formatted_context("{\"cwd\":\"project\"}")
            .user("first question")
            .build();
        session.push_event(AgentConversationEvent::Assistant("prior answer".into()));
        let transcript = session.events[1..].to_vec();

        session.replace_initial_system_prompt("updated prompt");

        assert_eq!(
            session.events.first(),
            Some(&AgentConversationEvent::System("updated prompt".into()))
        );
        assert_eq!(&session.events[1..], transcript.as_slice());
    }

    #[test]
    fn resumed_session_counts_steps_after_latest_user_event() {
        let mut session = AgentSession::builder().steps(1).user("first run").build();
        session.push_event(AgentConversationEvent::ToolCalls(vec![ToolCall::new(
            "old",
            serde_json::Value::Null,
            "old",
        )]));
        assert!(session.steps_exhausted());

        session.push_event(AgentConversationEvent::User("resumed run".into()));
        assert!(!session.steps_exhausted());

        session.push_event(AgentConversationEvent::ToolCalls(vec![ToolCall::new(
            "new",
            serde_json::Value::Null,
            "new",
        )]));
        assert!(session.steps_exhausted());
    }

    #[test]
    fn translates_round_trip_between_agent_and_core_sessions() {
        let mut agent_session = AgentSession::builder()
            .steps(12)
            .system("sys")
            .user("hello")
            .build();
        agent_session.update_scratchpad(Scratchpad {
            main_goal: "goal".into(),
            completed_milestones: vec!["m1".into()],
            current_focus: "focus".into(),
            vital_findings: vec!["f1".into()],
        });

        let core_session = CoreAgentSession::from(&agent_session);
        assert_eq!(
            core_session.events,
            agent_session
                .events
                .iter()
                .cloned()
                .map(ConversationEvent::from)
                .collect::<Vec<_>>()
        );
        assert_eq!(core_session.scratchpad, agent_session.scratchpad);

        let restored = AgentSession::from(core_session).with_steps(12);
        assert_eq!(restored.steps, 12);
        assert_eq!(restored.events, agent_session.events);
        assert_eq!(restored.scratchpad, agent_session.scratchpad);
        assert!(restored.final_answer.is_none());
    }

    #[test]
    fn task_notifications_do_not_reset_step_count() {
        let mut session = AgentSession::builder().steps(2).user("start").build();
        session.push_event(AgentConversationEvent::ToolCalls(vec![ToolCall::new(
            "t1",
            serde_json::Value::Null,
            "c1",
        )]));
        assert!(!session.steps_exhausted());

        session.push_event(AgentConversationEvent::BackgroundToolNotification(
            "<tasks_notifications>\n- Job `j1` (completed):\nok\n</tasks_notifications>".into(),
        ));
        assert!(!session.steps_exhausted());
        assert!(matches!(
            ConversationEvent::from(session.events.last().unwrap().clone()),
            ConversationEvent::User(message)
                if message.contains("<tasks_notifications>")
        ));

        session.push_event(AgentConversationEvent::ToolCalls(vec![ToolCall::new(
            "t2",
            serde_json::Value::Null,
            "c2",
        )]));
        assert!(session.steps_exhausted());
    }
}
