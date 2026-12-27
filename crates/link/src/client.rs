use crate::wire::{FromClient, FromServer, LINK_VERSION, encode, read, write};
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
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::{mpsc, oneshot},
};

/// How a system reaches the socket of the app.
#[cfg_attr(unix, path = "client/unix.rs")]
#[cfg_attr(windows, path = "client/windows.rs")]
mod platform;

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    /// Nobody listens, so the app is closed.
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

/// Returns when the client is dropped.
async fn send(mut lines: mpsc::UnboundedReceiver<Vec<u8>>, mut writer: impl AsyncWrite + Unpin) {
    while let Some(line) = lines.recv().await {
        if writer.write_all(&line).await.is_err() {
            // The app has gone. Answers it sent before that can still be read.
            return std::future::pending().await;
        }
    }
}

/// Returns when the app has closed the connection.
async fn receive(
    mut reader: BufReader<impl AsyncRead + Unpin>,
    answers: &Mutex<Option<HashMap<u64, oneshot::Sender<Told>>>>,
    most: usize,
) {
    while let Ok(Some(message)) = read::<FromServer>(&mut reader, most).await {
        let (id, answer) = match message {
            FromServer::Answer { id, text, ticket } => {
                (id, Ok(Reply::Answer(Answer { text, ticket })))
            }
            FromServer::Page { id, page } => (id, Ok(Reply::Page(page))),
            FromServer::Failed { id, error } => (id, Err(error)),
            FromServer::Welcome | FromServer::Refused { .. } => return,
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
}

/// Opens the way in without a greeting, for tests that speak for themselves.
///
/// # Errors
/// Returns an error when nobody listens.
#[doc(hidden)]
pub async fn open_silently(
    socket: &Path,
    defaults: &Defaults,
) -> io::Result<(
    impl AsyncRead + Unpin + Send + 'static,
    impl AsyncWrite + Unpin + Send + 'static,
)> {
    platform::open(socket, defaults.link.message_max_bytes).await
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
        let limits = &defaults.link;
        let most = limits.message_max_bytes;
        let hello = FromClient::Hello {
            version: LINK_VERSION,
            key: key.to_owned(),
        };
        let greeting = async {
            let (reader, mut writer) = platform::open(socket, most).await?;
            let mut reader = BufReader::new(reader);
            write(&mut writer, &hello, most).await?;
            let answer = read::<FromServer>(&mut reader, most).await?;
            Ok::<_, io::Error>((reader, writer, answer))
        };
        let patience = Duration::from_millis(limits.hello_timeout_ms);
        let (reader, writer) = match tokio::time::timeout(patience, greeting).await {
            Ok(Ok((reader, writer, Some(FromServer::Welcome)))) => (reader, writer),
            Ok(Ok((_, _, Some(FromServer::Refused { error })))) => {
                return Err(ConnectError::Refused(error));
            }
            _ => return Err(ConnectError::NotRunning),
        };
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let (outgoing, lines) = mpsc::unbounded_channel::<Vec<u8>>();
        let answers = Arc::clone(&waiting);
        tokio::spawn(async move {
            // Whichever ends first ends the other, and both ends of the connection with it.
            tokio::select! {
                () = send(lines, writer) => {}
                () = receive(reader, &answers, most) => {}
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
