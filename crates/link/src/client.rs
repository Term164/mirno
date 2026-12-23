use crate::wire::{FromClient, encode};
use mirno_contracts::{
    Defaults, ErrorCode, ServiceError, ToolCall, ViewPage, ViewRequest, ViewTicket,
};
use std::{
    collections::HashMap,
    io,
    path::Path,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::sync::{mpsc, oneshot};

/// The way in is a private socket, which only some systems have.
#[cfg_attr(unix, path = "client/unix.rs")]
#[cfg_attr(not(unix), path = "client/none.rs")]
mod platform;

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    /// Nobody listens, so the app is closed or this system has no link.
    #[error("Mirno is not running.")]
    NotRunning,
    /// The app answered and said no. The key may have been taken back.
    #[error("{}", .0.message)]
    Refused(ServiceError),
}

/// What a tool call gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// For the model.
    pub text: String,
    /// For the view, and never for the model.
    pub ticket: Option<ViewTicket>,
}

#[derive(Debug)]
enum Reply {
    Answer(Answer),
    Page(Box<ViewPage>),
}

type Told = Result<Reply, ServiceError>;
type Waiting = Arc<Mutex<Option<HashMap<u64, oneshot::Sender<Told>>>>>;

/// A connection to the running app. Calls can overlap.
#[derive(Debug)]
pub struct Client {
    waiting: Waiting,
    next: AtomicU64,
    /// Whole lines, sent by a task of its own. A call that is given up while it is sent would
    /// otherwise leave half a line behind.
    outgoing: mpsc::UnboundedSender<Vec<u8>>,
    most: usize,
}

/// Takes the call back when it is dropped before the answer came.
struct Asked<'a> {
    client: &'a Client,
    id: u64,
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        let mut waiting = self
            .client
            .waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let unanswered = waiting.as_mut().and_then(|open| open.remove(&self.id));
        if unanswered.is_some()
            && let Ok(line) = encode(&FromClient::Cancel { id: self.id }, self.client.most)
        {
            let _ = self.client.outgoing.send(line);
        }
    }
}

fn gone() -> ServiceError {
    ServiceError::new(
        ErrorCode::AppNotRunning,
        "The link to Mirno ended before the answer came. Try again.",
    )
}

impl Client {
    /// # Errors
    /// Returns an error when the app is not there or does not accept the key.
    pub async fn connect(
        socket: &Path,
        key: &str,
        defaults: &Defaults,
    ) -> Result<Self, ConnectError> {
        platform::connect(socket, key, defaults).await
    }

    /// False once Mirno has closed the connection. No call made after that was sent.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    /// Calls a tool. Dropping the call stops it in Mirno too.
    ///
    /// # Errors
    /// Returns the service's own error, or `APP_NOT_RUNNING` when the link has ended.
    pub async fn call(&self, call: ToolCall) -> Result<Answer, ServiceError> {
        match self.ask(|id| FromClient::Call { id, call }).await? {
            Reply::Answer(answer) => Ok(answer),
            Reply::Page(_) => Err(gone()),
        }
    }

    /// Fetches one page for a view.
    ///
    /// # Errors
    /// Returns the service's own error, or `APP_NOT_RUNNING` when the link has ended.
    pub async fn view(&self, request: ViewRequest) -> Result<ViewPage, ServiceError> {
        match self.ask(|id| FromClient::View { id, request }).await? {
            Reply::Page(page) => Ok(*page),
            Reply::Answer(_) => Err(gone()),
        }
    }

    async fn ask(&self, message: impl FnOnce(u64) -> FromClient) -> Told {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let line = encode(&message(id), self.most).map_err(|error| match error.kind() {
            io::ErrorKind::FileTooLarge => {
                ServiceError::new(ErrorCode::InvalidRequest, "This call is too long.")
            }
            _ => gone(),
        })?;
        let (tell, told) = oneshot::channel();
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
            .ok_or_else(gone)?
            .insert(id, tell);
        let _asked = Asked { client: self, id };
        self.outgoing.send(line).map_err(|_| gone())?;
        told.await.map_err(|_| gone())?
    }
}
