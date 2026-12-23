use thiserror::Error;

/// Core domain and infrastructure-boundary error type.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("not found: {0}")]
    NotFound(String),

    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("database error: {0}")]
    Database(String),

    #[error("metadata error: {0}")]
    Metadata(String),

    #[error("integrity verification failed: {0}")]
    Integrity(String),

    #[error("audio playback error: {0}")]
    Audio(String),

    #[error("audio conversion error: {0}")]
    Conversion(String),

    #[error("policy violation: {0}")]
    PolicyViolation(String),

    #[error("network error: {0}")]
    Network(String),

    #[error("rate limited: {0}")]
    RateLimited(String),

    #[error("filesystem error: {0}")]
    Io(#[from] std::io::Error),

    #[error("internal error: {0}")]
    Internal(String),
}

pub type CoreResult<T> = Result<T, CoreError>;
