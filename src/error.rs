use crate::output::printable_text;
use remarkable_cloud::{Error as Cloud, ErrorKind, UpdateState};
use std::{
    error::Error as _,
    io::{self, Write},
    path::Path,
};

/// Rejected response bodies are reported up to this many bytes.
const STATUS_BODY: usize = 4096;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}", cloud_text(.0))]
    Cloud(#[from] Cloud),
    #[error(transparent)]
    Render(#[from] remarkable_render::Error),
    #[error(transparent)]
    Ink(#[from] remarkable_ink::Error),
    #[error(transparent)]
    Stroke(#[from] rmscene::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Zip(#[from] zip::result::ZipError),
    #[error("credentials file not found at {0}")]
    Credentials(String),
    #[error("page index out of bounds: {index} (document has {pages} pages)")]
    Page { index: usize, pages: usize },
    #[error("page index out of bounds: page index {0}")]
    PdfPage(usize),
    #[error("context deadline exceeded")]
    Deadline,
    #[error("command cancelled")]
    Cancelled,
    #[error("{0}")]
    Message(String),
    #[error("{0}")]
    Commit(Box<Error>),
    #[error("{0}")]
    Interrupted(#[source] Box<Error>),
    #[error("{0}")]
    Context(String, #[source] Box<Error>),
    #[error("{}", joined(.0))]
    Multiple(Vec<Error>),
}
fn joined(errors: &[Error]) -> String {
    errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

/// A server's reason is shown escaped and bounded; transport failures name their causes.
fn cloud_text(error: &Cloud) -> String {
    match error {
        Cloud::Status(status) => {
            let mut text = status
                .kind
                .map_or_else(String::new, |kind| format!("{kind}: "));
            text.push_str(&format!(
                "{} failed with status {}",
                status.op, status.status_code
            ));
            let mut end = status.body.len().min(STATUS_BODY);
            while !status.body.is_char_boundary(end) {
                end -= 1;
            }
            let body = &status.body[..end];
            if !body.is_empty() {
                text.push_str(": ");
                text.push_str(&printable_text(body.as_bytes()).replace('"', "\\\""));
            }
            if end < status.body.len() {
                text.push_str(" [truncated]");
            }
            text
        }
        Cloud::Http(error) => {
            let mut text = error.to_string();
            let mut source = error.source();
            while let Some(cause) = source {
                let cause_text = cause.to_string();
                if !text.contains(&cause_text) {
                    text.push_str(": ");
                    text.push_str(&cause_text);
                }
                source = cause.source();
            }
            text
        }
        Cloud::Multiple(errors) => errors.iter().map(cloud_text).collect::<Vec<_>>().join("\n"),
        error => error.to_string(),
    }
}

pub type Result<T> = std::result::Result<T, Error>;
pub trait ResultExt<T> {
    fn context(self, context: impl Into<String>) -> Result<T>;
}
impl<T, E: Into<Error>> ResultExt<T> for std::result::Result<T, E> {
    fn context(self, context: impl Into<String>) -> Result<T> {
        self.map_err(|error| error.into().context(context))
    }
}
pub fn message(value: impl Into<String>) -> Error {
    Error::Message(value.into())
}
pub fn read_file(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).context(format!("open {}", path.display()))
}
/// Writes an output file; a new one is readable by everyone the umask allows.
pub fn write_file(path: &Path, data: &[u8]) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o644);
    options
        .open(path)
        .and_then(|mut file| file.write_all(data))
        .context(format!("open {}", path.display()))
}
pub fn create_dirs(path: &Path, context: &str) -> Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o755);
    builder.create(path).context(context)
}
pub fn after_commit(state: UpdateState, error: Error) -> Error {
    if matches!(state, UpdateState::CommitUnknown | UpdateState::Committed) {
        Error::Commit(Box::new(error))
    } else {
        error
    }
}
/// Whether a failure at the commit proves the root was not changed: the server
/// rejected the commit or its renewed credentials, or no request was sent.
pub fn commit_rejected(error: &Cloud) -> bool {
    match error {
        Cloud::Status(status) => {
            (400..500).contains(&status.status_code) || status.op == "renew user token"
        }
        error => matches!(
            error.kind(),
            Some(ErrorKind::Unauthorized | ErrorKind::GenerationConflict)
        ),
    }
}
/// The state a failed write reports, after settling a commit the server rejected.
pub fn settled(state: UpdateState, error: &Cloud) -> UpdateState {
    if state == UpdateState::CommitUnknown && commit_rejected(error) {
        UpdateState::Staged
    } else {
        state
    }
}
impl Error {
    pub fn context(self, context: impl Into<String>) -> Self {
        Self::Context(format!("{}: {self}", context.into()), Box::new(self))
    }
    fn any(&self, test: &dyn Fn(&Cloud) -> bool) -> bool {
        fn cloud(error: &Cloud, test: &dyn Fn(&Cloud) -> bool) -> bool {
            match error {
                Cloud::Multiple(errors) => errors.iter().any(|error| cloud(error, test)),
                error => test(error),
            }
        }
        match self {
            Self::Cloud(error) => cloud(error, test),
            Self::Commit(error) | Self::Interrupted(error) | Self::Context(_, error) => {
                error.any(test)
            }
            Self::Multiple(errors) => errors.iter().any(|error| error.any(test)),
            _ => false,
        }
    }
    pub fn is_missing_item(&self) -> bool {
        self.any(&|error| error.kind() == Some(ErrorKind::ItemNotFound))
    }
    /// Whether pairing again is the remedy.
    pub fn needs_pairing(&self) -> bool {
        fn missing(error: &Error) -> bool {
            match error {
                Error::Credentials(_) => true,
                Error::Commit(error) | Error::Interrupted(error) | Error::Context(_, error) => {
                    missing(error)
                }
                Error::Multiple(errors) => errors.iter().any(missing),
                _ => false,
            }
        }
        missing(self) || self.any(&|error| error.kind() == Some(ErrorKind::Unauthorized))
    }
    pub fn exit_status(&self) -> u8 {
        match self {
            Self::Commit(_) => 6,
            Self::Context(_, error) | Self::Interrupted(error) => error.exit_status(),
            Self::Multiple(errors) => errors
                .iter()
                .map(Self::exit_status)
                .max_by_key(|status| precedence(*status))
                .unwrap_or(1),
            Self::Credentials(_) => 4,
            Self::Cloud(error) => cloud_status(error),
            Self::Render(remarkable_render::Error::PageOutOfBounds { .. })
            | Self::Page { .. }
            | Self::PdfPage(_) => 3,
            Self::Io(error) if error.kind() == io::ErrorKind::NotFound => 3,
            Self::Render(remarkable_render::Error::Io(error))
                if error.kind() == io::ErrorKind::NotFound =>
            {
                3
            }
            Self::Ink(error) if has_not_found(error) => 3,
            Self::Deadline => 5,
            _ => 1,
        }
    }
}
fn precedence(status: u8) -> u8 {
    match status {
        6 => 5,
        4 => 4,
        5 => 3,
        3 => 2,
        _ => 1,
    }
}
fn cloud_status(error: &Cloud) -> u8 {
    if let Cloud::Multiple(errors) = error {
        return errors
            .iter()
            .map(cloud_status)
            .max_by_key(|status| precedence(*status))
            .unwrap_or(1);
    }
    if error.kind() == Some(ErrorKind::Unauthorized) {
        return 4;
    }
    match error {
        Cloud::Status(error)
            if error.body_error.is_some()
                || error.status_code >= 500
                || [408, 429].contains(&error.status_code) =>
        {
            5
        }
        Cloud::AttemptTimeout(_) => 5,
        Cloud::Http(error) if failed_network(error) => 5,
        Cloud::Io(error) if error.kind() == io::ErrorKind::NotFound => 3,
        _ if error.kind() == Some(ErrorKind::ItemNotFound) => 3,
        _ => 1,
    }
}
fn has_not_found(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut source = Some(error);
    while let Some(err) = source {
        if let Some(io_err) = err.downcast_ref::<io::Error>()
            && io_err.kind() == io::ErrorKind::NotFound
        {
            return true;
        }
        source = err.source();
    }
    false
}
fn failed_network(error: &reqwest::Error) -> bool {
    if error.is_timeout() || error.is_body() || error.is_decode() || error.is_dns() {
        return true;
    }
    let mut source = error.source();
    while let Some(error) = source {
        if let Some(error) = error.downcast_ref::<io::Error>()
            && matches!(
                error.kind(),
                io::ErrorKind::ConnectionRefused
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::NotConnected
                    | io::ErrorKind::BrokenPipe
                    | io::ErrorKind::TimedOut
                    | io::ErrorKind::UnexpectedEof
                    | io::ErrorKind::HostUnreachable
                    | io::ErrorKind::NetworkUnreachable
            )
        {
            return true;
        }
        if let Some(error) = error.downcast_ref::<hyper::Error>()
            && (error.is_incomplete_message() || error.is_closed())
        {
            return true;
        }
        source = error.source();
    }
    false
}
