use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// A file or folder could not be read or written.
    Io(String),
    /// The library's own database failed.
    Store(String),
    /// A kind of file this engine cannot show (a video, or a photo format
    /// it has no reader for).
    Unsupported(String),
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) | Error::Store(e) | Error::Unsupported(e) | Error::Other(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e.to_string())
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Store(e.to_string())
    }
}
