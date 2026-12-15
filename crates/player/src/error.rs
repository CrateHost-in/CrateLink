//! Error types for track loading, decoding, and playback.

use std::backtrace::Backtrace;
use std::fmt;

/// Severity of a [`FriendlyException`], matching Lavalink v4's `Exception.severity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// Known and expected (e.g., no matches, unsupported URL).
    Common,
    /// Possibly caused by external factors (e.g., upstream HTTP error or timeout).
    Suspicious,
    /// Unexpected internal error or bug.
    Fault,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Common => write!(f, "common"),
            Self::Suspicious => write!(f, "suspicious"),
            Self::Fault => write!(f, "fault"),
        }
    }
}

/// A client-safe exception with optional technical cause and captured backtrace.
#[derive(Debug, Clone)]
pub struct FriendlyException {
    /// User-facing error message.
    pub message: String,
    /// Error severity.
    pub severity: Severity,
    /// Optional technical cause string.
    pub cause: Option<String>,
    /// Captured backtrace string.
    pub cause_stack_trace: String,
}

impl FriendlyException {
    /// Create a new [`FriendlyException`] with the given message and severity.
    pub fn new(message: impl Into<String>, severity: Severity) -> Self {
        let bt = Backtrace::capture();
        let trace = match bt.status() {
            std::backtrace::BacktraceStatus::Captured => bt.to_string(),
            _ => String::new(),
        };
        Self {
            message: message.into(),
            severity,
            cause: None,
            cause_stack_trace: trace,
        }
    }

    /// Create a [`Severity::Common`] exception.
    pub fn common(message: impl Into<String>) -> Self {
        Self::new(message, Severity::Common)
    }

    /// Create a [`Severity::Suspicious`] exception.
    pub fn suspicious(message: impl Into<String>) -> Self {
        Self::new(message, Severity::Suspicious)
    }

    /// Create a [`Severity::Fault`] exception.
    pub fn fault(message: impl Into<String>) -> Self {
        Self::new(message, Severity::Fault)
    }

    /// Attach a technical cause string.
    pub fn with_cause(mut self, cause: impl Into<String>) -> Self {
        self.cause = Some(cause.into());
        self
    }
}

impl fmt::Display for FriendlyException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.cause {
            Some(cause) => write!(f, "{} ({})", self.message, cause),
            None => write!(f, "{}", self.message),
        }
    }
}

impl std::error::Error for FriendlyException {}

/// Convenience result alias using [`FriendlyException`].
pub type Result<T> = std::result::Result<T, FriendlyException>;
