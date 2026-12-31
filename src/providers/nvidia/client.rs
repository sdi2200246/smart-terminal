use super::adapters::to_nvidia_model_string;
use crate::core::{
    AgentRequest, AgentResponse, AgentToolCall, CoreAgentSession, LLMProvider, ProviderError,
};
use crate::providers::{
    ClientConfig, GenericLlmClient, LlmStructuredOutput, LlmToolCall, OpenAiError, OpenAiRequest,
    OpenAiResponse, ProviderCodec, build_openai_request, build_openai_structured_request,
};
use reqwest::StatusCode;
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};
use serde_json::Value;
use std::time::Duration;

pub type NvidiaError = OpenAiError;

#[derive(Clone)]
pub struct NvidiaProtocol;

impl ProviderCodec for NvidiaProtocol {
    type Request = OpenAiRequest;
    type Response = OpenAiResponse;
    type Error = OpenAiError;

    fn build_complete_request(&self, req: &AgentRequest<'_>) -> Self::Request {
        let mut request = build_openai_request(req, to_nvidia_model_string(req.model.get_name()));
        if !request.tools.is_empty() {
            request.parallel_tool_calls = Some(true);
        }
        request
    }

    fn build_structured_request(&self, session: &CoreAgentSession, schema: Value) -> Self::Request {
        build_openai_structured_request(session, schema, "nvidia/nemotron-3.5-super-vl-120b-a12b")
    }

    fn parse_agent_responce(&self, res: Self::Response) -> Result<AgentResponse, Self::Error> {
        let calls: Vec<LlmToolCall> = Vec::<LlmToolCall>::try_from(res)?;
        let agent_calls: Vec<AgentToolCall> = calls
            .into_iter()
            .map(|call| AgentToolCall::new(call.name, call.id, call.args, None))
            .collect();
        Ok(AgentResponse::from(agent_calls))
    }

    fn parse_structured(&self, res: Self::Response) -> Result<Value, Self::Error> {
        let out = LlmStructuredOutput::try_from(res)?;
        Ok(out.value)
    }

    fn map_status_error(&self, status: StatusCode, body: String) -> Self::Error {
        if status == StatusCode::PAYLOAD_TOO_LARGE
            || (status == StatusCode::BAD_REQUEST
                && (body.contains("context_length_exceeded")
                    || body.contains("maximum context length")))
        {
            return OpenAiError::TokenLimit { body };
        }
        if status == StatusCode::BAD_REQUEST
            && (body.contains("tool_use_failed")
                || body.contains("output_parse_failed")
                || body.contains("tool_call")
                || body.contains("function"))
        {
            return OpenAiError::InvalidToolCall {
                body,
                rejected_call: None,
            };
        }
        OpenAiError::Protocol { status, body }
    }

    fn map_network_error(&self, err: reqwest::Error) -> Self::Error {
        if err.is_timeout() {
            OpenAiError::Timeout { source: err }
        } else {
            OpenAiError::Network { source: err }
        }
    }
}

#[derive(Clone)]
pub struct NvidiaClient {
    inner: GenericLlmClient<NvidiaProtocol>,
}

impl NvidiaClient {
    pub fn pooled() -> Self {
        Self::build(2)
    }

    pub fn no_pool() -> Self {
        Self::build(0)
    }

    fn build(_max_idle: usize) -> Self {
        let api_key = std::env::var("NVIDIA_API_KEY").expect("Missing NVIDIA_API_KEY");

        let mut headers = HeaderMap::new();
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {api_key}")).expect("Invalid header value"),
        );

        let config = ClientConfig {
            base_url: "https://integrate.api.nvidia.com/v1/chat/completions".into(),
            headers,
            timeout: Duration::from_secs(60),
        };

        Self {
            inner: GenericLlmClient::new(config, NvidiaProtocol),
        }
    }
}

impl Default for NvidiaClient {
    fn default() -> Self {
        Self::no_pool()
    }
}

#[async_trait::async_trait]
impl LLMProvider for NvidiaClient {
    async fn complete(&self, request: AgentRequest<'_>) -> Result<AgentResponse, ProviderError> {
        self.inner.run_complete(&request).await
    }

    async fn complete_structured(
        &self,
        session: &CoreAgentSession,
        schema: Value,
    ) -> Result<Value, ProviderError> {
        self.inner.run_complete_structured(session, schema).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn nvidia_response(
        tool_name: &str,
        tool_id: &str,
        arguments: serde_json::Value,
    ) -> OpenAiResponse {
        serde_json::from_value(json!({
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "tool_calls": [{
                        "id": tool_id,
                        "type": "function",
                        "function": {
                            "name": tool_name,
                            "arguments": arguments.to_string()
                        }
                    }]
                }
            }]
        }))
        .unwrap()
    }

    #[test]
    fn parses_tool_call_response() {
        let protocol = NvidiaProtocol;
        let res = nvidia_response("bash", "call_123", json!({ "command": "ls" }));
        let parsed = protocol.parse_agent_responce(res).unwrap();
        let call = &parsed.calls()[0];
        assert_eq!(call.name(), "bash");
        assert_eq!(call.id(), "call_123");
        assert_eq!(call.arguments()["command"], "ls");
    }
}
