use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq)]
pub struct RejectedToolCall {
    pub name: String,
    pub arguments: Value,
    pub reason: String,
}

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("Token limit exceeded")]
    TokenLimit {
        #[source]
        source: anyhow::Error,
    },

    #[error("Invalid tool call from model")]
    InvalidToolCall {
        #[source]
        source: anyhow::Error,
        rejected_call: Option<RejectedToolCall>,
    },

    #[error("Malformed model response")]
    MalformedResponse {
        #[source]
        source: anyhow::Error,
    },

    #[error("API request rejected")]
    Protocol {
        #[source]
        source: anyhow::Error,
    },
}

#[derive(Debug, Error)]
pub enum InternalError {
    #[error("Tool execution failed: {source}")]
    Tool {
        #[source]
        source: anyhow::Error,
    },

    #[error("Session initialization failed")]
    SessionInit {
        #[source]
        source: anyhow::Error,
    },
}
