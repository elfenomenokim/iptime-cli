use std::fmt;
use std::io;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Printed as it is, without the "error:" prefix.
    Plain,
    Other,
    /// The router could not be reached.
    Connect,
    /// The classic admin UI cannot do this.
    OldUi,
    /// The router refused the login; never repeated.
    Login,
    /// The router answered a call with an error object.
    Api,
    /// A settings read did not match a supported schema.
    Snapshot,
}

#[derive(Debug)]
pub struct Error {
    pub kind: Kind,
    pub text: String,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(kind: Kind, text: impl Into<String>) -> Self {
        Self { kind, text: text.into() }
    }

    pub fn file(error: &io::Error, path: &Path) -> Self {
        Self::new(Kind::Other, format!("{}: {}", os_text(error), crate::text::quoted(&path.to_string_lossy())))
    }
}

/// Any failure with the usual "error:" line and exit code 1.
pub fn fail<T>(text: impl Into<String>) -> Result<T> {
    Err(Error::new(Kind::Other, text))
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::new(Kind::Other, os_text(&error))
    }
}

/// "[Errno 61] Connection refused", as earlier versions wrote it.
pub fn os_text(error: &io::Error) -> String {
    let text = error.to_string();
    match error.raw_os_error() {
        Some(code) => {
            let name = if cfg!(windows) { "WinError" } else { "Errno" };
            format!("[{name} {code}] {}", text.trim_end_matches(&format!(" (os error {code})")))
        }
        None => text,
    }
}
