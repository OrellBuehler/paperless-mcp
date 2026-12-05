use std::fmt;

#[derive(Debug, Clone)]
pub struct Error {
    pub name: &'static str,
    pub message: String,
}

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            name: "Error",
            message: message.into(),
        }
    }

    pub fn named(name: &'static str, message: impl Into<String>) -> Self {
        Self {
            name,
            message: message.into(),
        }
    }

    pub fn null_read(key: &str) -> Self {
        Self::named(
            "TypeError",
            format!("Cannot read properties of null (reading '{key}')"),
        )
    }

    pub fn is_plain(&self) -> bool {
        self.name == "Error"
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.message.is_empty() {
            f.write_str(self.name)
        } else {
            write!(f, "{}: {}", self.name, self.message)
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;
