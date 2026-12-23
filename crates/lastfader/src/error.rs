use std::fmt;

/// An expected failure. `code` is stable and safe to match on.
#[derive(Debug, Clone)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
    pub hint: Option<String>,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Bad arguments, recipe or audio file.
    Invalid,
    /// The request was valid but no result met it.
    NoResult,
    /// Missing dependency or runtime failure.
    Runtime,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn invalid(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), hint: None, kind: Kind::Invalid }
    }
    pub fn no_result(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), hint: None, kind: Kind::NoResult }
    }
    pub fn runtime(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), hint: None, kind: Kind::Runtime }
    }
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for Error {}
