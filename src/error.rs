//! The error type used across the app. Kinds mirror the exception types that callers tell apart.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Io,
    FileNotFound,
    DirectoryNotFound,
    UnauthorizedAccess,
    /// A request failed; holds the HTTP status if there was a response
    Http(Option<u16>),
    /// The request took longer than the client timeout
    Timeout,
    /// The operation was cancelled by the user
    Cancelled,
    Json,
    Xml,
    Zip,
    Format,
    ArgumentNull,
    ChecksumFailed,
    InvalidChannel(Option<u16>),
    /// There is no Roblox version with that name
    VersionNotFound,
    InvalidHttpResponse,
    CustomTheme,
    NotSupported,
    InvalidOperation,
    Win32,
    Application,
    Panic,
    Other,
}

#[derive(Clone)]
pub struct Error {
    pub kind: Kind,
    pub message: String,
    /// English version of a translated message, for logging
    pub english: Option<String>,
    pub inner: Option<Box<Error>>,
    pub hresult: u32,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub fn new(kind: Kind, message: impl Into<String>) -> Self {
        let hresult = match kind {
            Kind::Io => 0x80131620,
            Kind::FileNotFound => 0x80070002,
            Kind::DirectoryNotFound => 0x80070003,
            Kind::UnauthorizedAccess => 0x80070005,
            Kind::Timeout | Kind::Cancelled => 0x8013153B,
            Kind::Format => 0x80131537,
            Kind::ArgumentNull => 0x80004003,
            Kind::NotSupported => 0x80131515,
            Kind::InvalidOperation => 0x80131509,
            Kind::Win32 => 0x80004005,
            Kind::Application => 0x80131600,
            _ => 0x80131500,
        };

        Self { kind, message: message.into(), english: None, inner: None, hresult }
    }

    pub fn other(message: impl Into<String>) -> Self {
        Self::new(Kind::Other, message)
    }

    pub fn cancelled() -> Self {
        Self::new(Kind::Cancelled, "A task was canceled.")
    }

    pub fn with_inner(mut self, inner: Error) -> Self {
        self.inner = Some(Box::new(inner));
        self
    }

    pub fn last_os_error() -> Self {
        std::io::Error::last_os_error().into()
    }

    /// Names are the ones the logs and the exception dialog have always used
    pub fn type_name(&self) -> &'static str {
        match self.kind {
            Kind::Io => "System.IO.IOException",
            Kind::FileNotFound => "System.IO.FileNotFoundException",
            Kind::DirectoryNotFound => "System.IO.DirectoryNotFoundException",
            Kind::UnauthorizedAccess => "System.UnauthorizedAccessException",
            Kind::Http(_) => "System.Net.Http.HttpRequestException",
            Kind::Timeout | Kind::Cancelled => "System.Threading.Tasks.TaskCanceledException",
            Kind::Json => "System.Text.Json.JsonException",
            Kind::Xml => "System.Xml.XmlException",
            Kind::Zip => "ICSharpCode.SharpZipLib.Zip.ZipException",
            Kind::Format => "System.FormatException",
            Kind::ArgumentNull => "System.ArgumentNullException",
            Kind::ChecksumFailed => "Bloxstrap.Exceptions.ChecksumFailedException",
            Kind::InvalidChannel(_) => "Bloxstrap.Exceptions.InvalidChannelException",
            Kind::InvalidHttpResponse => "Bloxstrap.Exceptions.InvalidHTTPResponseException",
            Kind::CustomTheme => "Bloxstrap.Exceptions.CustomThemeException",
            Kind::NotSupported => "System.NotSupportedException",
            Kind::InvalidOperation => "System.InvalidOperationException",
            Kind::Win32 => "System.ComponentModel.Win32Exception",
            Kind::Application => "System.ApplicationException",
            Kind::VersionNotFound | Kind::Panic | Kind::Other => "System.Exception",
        }
    }

    pub fn is_cancellation(&self) -> bool {
        matches!(self.kind, Kind::Cancelled | Kind::Timeout)
    }
}

/// Full description, as written to the log
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.type_name())?;
        if !self.message.is_empty() {
            write!(f, ": {}", self.message)?;
        }
        if let Some(english) = self.english.as_ref().filter(|e| !e.is_empty() && **e != self.message) {
            write!(f, " ({english})")?;
        }
        if let Some(inner) = &self.inner {
            write!(f, "\r\n ---> {inner}\r\n   --- End of inner exception stack trace ---")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        use std::io::ErrorKind;

        let kind = match (e.raw_os_error(), e.kind()) {
            (Some(3), _) => Kind::DirectoryNotFound,
            (_, ErrorKind::NotFound) => Kind::FileNotFound,
            (Some(32 | 33), _) => Kind::Io,
            (_, ErrorKind::PermissionDenied) => Kind::UnauthorizedAccess,
            (_, ErrorKind::TimedOut) => Kind::Timeout,
            _ => Kind::Io,
        };

        let mut error = Error::new(kind, e.to_string());
        if let Some(code) = e.raw_os_error() {
            error.hresult = if code > 0 { 0x80070000 | (code as u32 & 0xFFFF) } else { code as u32 };
        }
        error
    }
}

impl From<windows::core::Error> for Error {
    fn from(e: windows::core::Error) -> Self {
        let kind = match e.code().0 as u32 {
            0x80070002 => Kind::FileNotFound,
            0x80070003 => Kind::DirectoryNotFound,
            0x80070005 => Kind::UnauthorizedAccess,
            _ => Kind::Win32,
        };
        let mut error = Error::new(kind, e.message());
        error.hresult = e.code().0 as u32;
        error
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::new(Kind::Json, e.to_string())
    }
}

impl From<roxmltree::Error> for Error {
    fn from(e: roxmltree::Error) -> Self {
        Error::new(Kind::Xml, e.to_string())
    }
}

impl From<zip::result::ZipError> for Error {
    fn from(e: zip::result::ZipError) -> Self {
        match e {
            zip::result::ZipError::Io(io) => io.into(),
            other => Error::new(Kind::Zip, other.to_string()),
        }
    }
}

impl From<std::num::ParseIntError> for Error {
    fn from(e: std::num::ParseIntError) -> Self {
        Error::new(Kind::Format, e.to_string())
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        if e.is_timeout() {
            return Error::new(Kind::Timeout, "The request was canceled due to the configured HttpClient.Timeout of 30 seconds elapsing.")
                .with_inner(chain(&e));
        }
        if e.is_decode() && std::error::Error::source(&e).is_some_and(|s| s.is::<serde_json::Error>()) {
            return Error::new(Kind::Json, describe(&e));
        }
        Error::new(Kind::Http(e.status().map(|s| s.as_u16())), describe(&e))
    }
}

fn chain(e: &reqwest::Error) -> Error {
    Error::new(Kind::Http(None), describe(e))
}

/// The outer message of a reqwest error says very little, the useful part is in its sources
fn describe(e: &dyn std::error::Error) -> String {
    let mut text = e.to_string();
    let mut source = e.source();
    while let Some(inner) = source {
        let part = inner.to_string();
        if !text.contains(&part) {
            text.push_str(": ");
            text.push_str(&part);
        }
        source = inner.source();
    }
    text
}
