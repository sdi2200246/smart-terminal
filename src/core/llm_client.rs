use super::capability::ToolMetaData;
use super::error::ProviderError;
use super::model::Model;
use super::responce::AgentResponse;
use super::session::CoreAgentSession;
use serde_json::Value;

pub struct AgentRequest<'a> {
    pub model: &'a Model,
    pub session: &'a CoreAgentSession,
    pub tools_metadata: &'a [ToolMetaData],
}

#[async_trait::async_trait]
pub trait LLMProvider: Send + Sync {
    async fn complete(&self, request: AgentRequest<'_>) -> Result<AgentResponse, ProviderError>;

    async fn complete_structured(
        &self,
        session: &CoreAgentSession,
        schema: Value,
    ) -> Result<Value, ProviderError>;
}
