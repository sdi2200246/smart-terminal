use crate::core::{InternalError, PersistenceError, ProviderError};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AgentError {
    #[error("Infrastructure error")]
    Internal(#[from] InternalError),

    #[error("Domain error")]
    Provider(#[from] ProviderError),

    #[error("Persistence error: {0}")]
    Persistence(#[from] PersistenceError),

    #[error("Agent exhausted all steps without reaching a final answer")]
    StepsExhausted,

    #[error("Contract schema is invalid: {0}")]
    InvalidContract(String),

    #[error("Final answer does not satisfy the expected schema")]
    ScheemaViolation,
}
