use std::fmt;

/// Error category returned by the freshGram host or CBOR transport.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// Permission was not granted or chat is out of scope.
    Denied,
    /// Request arguments were malformed or out of range.
    Invalid,
    /// Target resource does not exist.
    NotFound,
    /// Storage or SQLite quota exceeded.
    Quota,
    /// Rate limit or concurrent call limit reached.
    Limit,
    /// Capability is unavailable in the current host context.
    Unavailable,
    /// Host operation failed.
    Failed,
    /// Pending async operation was cancelled.
    Cancelled,
    /// IPC/WASM transport or CBOR decoding error.
    Transport,
}

/// Error returned by SDK host calls and CBOR serialization.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Error {
    /// Machine-readable error category.
    pub kind: ErrorKind,
    /// Human-readable error message from the host or codec.
    pub message: String,
}

/// Convenience result alias for freshGram plugin operations.
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// Creates an error with the given kind and message.
    #[must_use]
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub(crate) fn from_response(code: &str, message: &str) -> Self {
        let kind = match code {
            "denied" => ErrorKind::Denied,
            "invalid" => ErrorKind::Invalid,
            "not_found" => ErrorKind::NotFound,
            "quota" => ErrorKind::Quota,
            "limit" => ErrorKind::Limit,
            "unavailable" => ErrorKind::Unavailable,
            "cancelled" => ErrorKind::Cancelled,
            _ => ErrorKind::Failed,
        };
        Self::new(kind, message)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.message.is_empty() {
            write!(f, "{:?}", self.kind)
        } else {
            write!(f, "{:?}: {}", self.kind, self.message)
        }
    }
}

impl std::error::Error for Error {}
