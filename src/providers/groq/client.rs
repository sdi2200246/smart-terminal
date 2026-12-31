use super::adapters::to_groq_model_string;
use crate::core::{
    AgentRequest, AgentResponse, AgentToolCall, CoreAgentSession, LLMProvider, ProviderError,
    RejectedToolCall,
};
use crate::providers::{
    ClientConfig, GenericLlmClient, LlmStructuredOutput, LlmToolCall, OpenAiError, OpenAiRequest,
    OpenAiResponse, ProviderCodec, build_openai_request,
};
use reqwest::StatusCode;
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};
use serde_json::Value;
use std::time::Duration;

pub type GroqError = OpenAiError;
pub type GroqRequest = OpenAiRequest;
pub type GroqResponse = OpenAiResponse;

#[derive(Clone)]
pub struct GroqProtocol;

impl ProviderCodec for GroqProtocol {
    type Request = GroqRequest;
    type Response = GroqResponse;
    type Error = GroqError;

    fn build_complete_request(&self, req: &AgentRequest<'_>) -> Self::Request {
        build_openai_request(req, to_groq_model_string(req.model.get_name()))
    }

    fn build_structured_request(&self, session: &CoreAgentSession, schema: Value) -> Self::Request {
        GroqRequest::structured(session, schema)
    }

    fn parse_agent_responce(&self, res: Self::Response) -> Result<AgentResponse, Self::Error> {
        let call = LlmToolCall::try_from(res)?;
        Ok(AgentResponse::single(AgentToolCall::new(
            call.name, call.id, call.args, None,
        )))
    }

    fn parse_structured(&self, res: Self::Response) -> Result<Value, Self::Error> {
        let out = LlmStructuredOutput::try_from(res)?;
        Ok(out.value)
    }

    fn map_status_error(&self, status: StatusCode, body: String) -> Self::Error {
        if status == StatusCode::PAYLOAD_TOO_LARGE {
            return GroqError::TokenLimit { body };
        }
        if status == StatusCode::BAD_REQUEST
            && (body.contains("tool_use_failed") || body.contains("output_parse_failed"))
        {
            let rejected_call = parse_groq_rejected_tool_call(&body);
            return GroqError::InvalidToolCall {
                body,
                rejected_call,
            };
        }
        GroqError::Protocol { status, body }
    }

    fn map_network_error(&self, err: reqwest::Error) -> Self::Error {
        if err.is_timeout() {
            GroqError::Timeout { source: err }
        } else {
            GroqError::Network { source: err }
        }
    }
}

#[derive(serde::Deserialize)]
struct GroqErrorEnvelope {
    error: GroqErrorPayload,
}

#[derive(serde::Deserialize)]
struct GroqErrorPayload {
    message: Option<String>,
    code: Option<String>,
    failed_generation: Option<String>,
}

#[derive(serde::Deserialize)]
struct GroqFailedGeneration {
    name: String,
    arguments: Value,
}

fn parse_groq_rejected_tool_call(body: &str) -> Option<RejectedToolCall> {
    let envelope: GroqErrorEnvelope = serde_json::from_str(body).ok()?;
    let payload = envelope.error;
    match payload.code.as_deref() {
        Some("tool_use_failed" | "output_parse_failed") => {}
        _ => return None,
    }
    let failed_gen = payload.failed_generation?;
    if failed_gen.trim().is_empty() {
        return None;
    }
    let parsed: GroqFailedGeneration = serde_json::from_str(&failed_gen).ok()?;
    if parsed.name.trim().is_empty() {
        return None;
    }
    let arguments = match parsed.arguments {
        Value::String(s) => serde_json::from_str::<Value>(&s).unwrap_or(Value::String(s)),
        other => other,
    };
    let reason = payload
        .message
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| "Tool call rejected by Groq".to_string());

    Some(RejectedToolCall {
        name: parsed.name,
        arguments,
        reason,
    })
}

#[derive(Clone)]
pub struct GroqClient {
    inner: GenericLlmClient<GroqProtocol>,
}

impl GroqClient {
    pub fn pooled() -> Self {
        Self::build(2)
    }
    pub fn no_pool() -> Self {
        Self::build(0)
    }

    fn build(_max_idle: usize) -> Self {
        let api_key = std::env::var("GROQ_API_KEY").expect("Missing GROQ_API_KEY");

        let mut headers = HeaderMap::new();
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {api_key}")).expect("Invalid header value"),
        );

        let config = ClientConfig {
            base_url: "https://api.groq.com/openai/v1/chat/completions".into(),
            headers,
            timeout: Duration::from_secs(30),
        };

        Self {
            inner: GenericLlmClient::new(config, GroqProtocol {}),
        }
    }
}

impl Default for GroqClient {
    fn default() -> Self {
        Self::no_pool()
    }
}

#[async_trait::async_trait]
impl LLMProvider for GroqClient {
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
mod unit {
    use super::*;
    use crate::core::AgentToolCall;
    use reqwest::StatusCode;
    use reqwest::header::AUTHORIZATION;
    use serde_json::json;

    fn groq_response(tool_name: &str, tool_id: &str, arguments: serde_json::Value) -> GroqResponse {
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
    fn final_answer_parses_as_tool_call() {
        let resp = groq_response("final_answer", "call_test", json!({"result":"42"}));
        let call = LlmToolCall::try_from(resp).unwrap();
        assert_eq!(call.name, "final_answer");
        assert_eq!(call.args, json!({"result": "42"}));
    }

    #[test]
    fn regular_tool_parses_as_tool_call() {
        let resp = groq_response("git_status", "call_test", json!({"path":"."}));
        let call = LlmToolCall::try_from(resp).unwrap();
        assert_eq!(call.name, "git_status");
        assert_eq!(call.args, json!({"path": "."}));
    }

    #[test]
    fn llm_tool_call_converts_to_agent_tool_call() {
        let resp = groq_response("final_answer", "call_test", json!({"result":"42"}));
        let llm_call = LlmToolCall::try_from(resp).unwrap();
        let agent_call = AgentToolCall::new(llm_call.name, llm_call.id, llm_call.args, None);
        assert_eq!(agent_call.name(), "final_answer");
        assert_eq!(agent_call.arguments().clone(), json!({"result": "42"}));
    }

    #[test]
    fn protocol_uses_default_empty_endpoint_path() {
        let protocol = GroqProtocol;
        let req = GroqRequest {
            ..Default::default()
        };

        let path = protocol.endpoint_path(&req);
        assert_eq!(path, "");
    }

    #[test]
    fn groq_client_initializes_with_correct_base_url_and_headers() {
        unsafe {
            std::env::set_var("GROQ_API_KEY", "test_groq_key_123");
        }

        let client = GroqClient::no_pool();

        assert_eq!(
            client.inner.config.base_url,
            "https://api.groq.com/openai/v1/chat/completions"
        );

        assert_eq!(client.inner.config.timeout, Duration::from_secs(30));

        let auth_header = client
            .inner
            .config
            .headers
            .get(AUTHORIZATION)
            .expect("Missing Authorization header");

        assert_eq!(auth_header.to_str().unwrap(), "Bearer test_groq_key_123");
    }

    #[test]
    fn maps_payload_too_large_error() {
        let protocol = GroqProtocol;
        let err = protocol.map_status_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Request context limit exceeded".into(),
        );

        match err {
            GroqError::TokenLimit { body } => {
                assert_eq!(body, "Request context limit exceeded")
            }
            _ => panic!("Expected GroqError::TokenLimit, got {:?}", err),
        }
    }

    #[test]
    fn maps_invalid_tool_call_error_tool_use_failed() {
        let protocol = GroqProtocol;
        let err = protocol.map_status_error(
            StatusCode::BAD_REQUEST,
            "Failed due to tool_use_failed during execution".into(),
        );

        match err {
            GroqError::InvalidToolCall { body, .. } => {
                assert_eq!(body, "Failed due to tool_use_failed during execution")
            }
            _ => panic!("Expected GroqError::InvalidToolCall, got {:?}", err),
        }
    }

    #[test]
    fn maps_invalid_tool_call_error_output_parse_failed() {
        let protocol = GroqProtocol;
        let err = protocol.map_status_error(
            StatusCode::BAD_REQUEST,
            "Failed due to output_parse_failed in schema".into(),
        );

        match err {
            GroqError::InvalidToolCall { body, .. } => {
                assert_eq!(body, "Failed due to output_parse_failed in schema")
            }
            _ => panic!("Expected GroqError::InvalidToolCall, got {:?}", err),
        }
    }

    #[test]
    fn maps_generic_protocol_error_on_standard_bad_request() {
        let protocol = GroqProtocol;
        let err =
            protocol.map_status_error(StatusCode::BAD_REQUEST, "invalid request parameters".into());

        match err {
            GroqError::Protocol { status, body } => {
                assert_eq!(status, StatusCode::BAD_REQUEST);
                assert_eq!(body, "invalid request parameters");
            }
            _ => panic!("Expected GroqError::Protocol, got {:?}", err),
        }
    }

    #[test]
    fn parse_tool_call_wraps_single_call_in_agent_response() {
        let protocol = GroqProtocol;
        let resp = groq_response("git_status", "call_test", json!({"path": "."}));
        let response = protocol.parse_agent_responce(resp).unwrap();
        assert_eq!(response.len(), 1);
        let call = &response.calls()[0];
        assert_eq!(call.name(), "git_status");
        assert_eq!(call.id(), "call_test");
        assert_eq!(call.arguments(), json!({"path": "."}));
    }

    #[test]
    fn parses_groq_rejected_tool_call_with_failed_generation() {
        let protocol = GroqProtocol;
        let body = serde_json::json!({
            "error": {
                "message": "Tool call validation failed: attempted to call tool 'json' which was not in request.tools",
                "type": "invalid_request_error",
                "code": "tool_use_failed",
                "failed_generation": "{\"name\": \"json\", \"arguments\": {\"cmd\": \"ls -la\", \"man\": \"List files\", \"scale\": \"Mostly\"}}"
            }
        })
        .to_string();

        let err = protocol.map_status_error(StatusCode::BAD_REQUEST, body);
        match err {
            GroqError::InvalidToolCall { rejected_call, .. } => {
                let rejected = rejected_call.expect("expected parsed rejected_call");
                assert_eq!(rejected.name, "json");
                assert_eq!(
                    rejected.arguments,
                    json!({"cmd": "ls -la", "man": "List files", "scale": "Mostly"})
                );
                assert!(rejected.reason.contains("attempted to call tool 'json'"));
            }
            _ => panic!("Expected GroqError::InvalidToolCall, got {:?}", err),
        }
    }

    #[test]
    fn unparseable_failed_generation_falls_back_to_none() {
        let protocol = GroqProtocol;
        let body = serde_json::json!({
            "error": {
                "message": "Failed to parse output",
                "type": "invalid_request_error",
                "code": "output_parse_failed",
                "failed_generation": "not valid json"
            }
        })
        .to_string();

        let err = protocol.map_status_error(StatusCode::BAD_REQUEST, body);
        match err {
            GroqError::InvalidToolCall { rejected_call, .. } => {
                assert!(rejected_call.is_none());
            }
            _ => panic!("Expected GroqError::InvalidToolCall, got {:?}", err),
        }
    }
}
