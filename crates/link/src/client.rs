use crate::wire::{FromClient, encode};
#[cfg(unix)]
use crate::wire::{FromServer, LINK_VERSION, read, write};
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
#[cfg(unix)]
use {
    std::time::Duration,
    tokio::io::{AsyncWriteExt, BufReader},
};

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
    #[cfg(unix)]
    pub async fn connect(
        socket: &Path,
        key: &str,
        defaults: &Defaults,
    ) -> Result<Self, ConnectError> {
        let limits = &defaults.link;
        let most = limits.message_max_bytes;
        let stream = tokio::net::UnixStream::connect(socket)
            .await
            .map_err(|_| ConnectError::NotRunning)?;
        let (reader, mut writer) = stream.into_split();
        let mut reader = BufReader::new(reader);
        let hello = FromClient::Hello {
            version: LINK_VERSION,
            key: key.to_owned(),
        };
        let greeting = async {
            write(&mut writer, &hello, most).await?;
            read::<FromServer>(&mut reader, most).await
        };
        let greeting =
            tokio::time::timeout(Duration::from_millis(limits.hello_timeout_ms), greeting).await;
        match greeting {
            Ok(Ok(Some(FromServer::Welcome))) => {}
            Ok(Ok(Some(FromServer::Refused { error }))) => {
                return Err(ConnectError::Refused(error));
            }
            _ => return Err(ConnectError::NotRunning),
        }
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let (outgoing, mut lines) = mpsc::unbounded_channel::<Vec<u8>>();
        tokio::spawn(async move {
            // Ends when the client is dropped, which closes the connection.
            while let Some(line) = lines.recv().await {
                if writer.write_all(&line).await.is_err() {
                    return;
                }
            }
        });
        let answers = Arc::clone(&waiting);
        tokio::spawn(async move {
            while let Ok(Some(message)) = read::<FromServer>(&mut reader, most).await {
                let (id, answer) = match message {
                    FromServer::Answer { id, text, ticket } => {
                        (id, Ok(Reply::Answer(Answer { text, ticket })))
                    }
                    FromServer::Page { id, page } => (id, Ok(Reply::Page(page))),
                    FromServer::Failed { id, error } => (id, Err(error)),
                    FromServer::Welcome | FromServer::Refused { .. } => break,
                };
                let asked = answers
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .as_mut()
                    .and_then(|open| open.remove(&id));
                if let Some(asked) = asked {
                    let _ = asked.send(answer);
                }
            }
            // Dropping the senders ends every call that still waits.
            answers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
        });
        Ok(Self {
            waiting,
            next: AtomicU64::new(0),
            outgoing,
            most,
        })
    }

    /// # Errors
    /// Always, because Mirno does not listen on this system.
    #[cfg(not(unix))]
    pub async fn connect(
        _socket: &Path,
        _key: &str,
        _defaults: &Defaults,
    ) -> Result<Self, ConnectError> {
        Err(ConnectError::NotRunning)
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
