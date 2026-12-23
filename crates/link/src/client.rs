use crate::wire::{FromClient, FromServer, LINK_VERSION, read, write};
use mirno_contracts::{Defaults, ErrorCode, ServiceError, ToolCall};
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
use tokio::{io::BufReader, sync::oneshot};

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    /// Nobody listens, so the app is closed or this system has no link.
    #[error("Mirno is not running.")]
    NotRunning,
    /// The app answered and said no. The key may have been taken back.
    #[error("{}", .0.message)]
    Refused(ServiceError),
}

type Answer = Result<String, ServiceError>;
type Waiting = Arc<Mutex<Option<HashMap<u64, oneshot::Sender<Answer>>>>>;

/// A connection to the running app. Calls can overlap.
#[derive(Debug)]
pub struct Client {
    waiting: Waiting,
    next: AtomicU64,
    #[cfg(unix)]
    most: usize,
    #[cfg(unix)]
    writer: tokio::sync::Mutex<tokio::net::unix::OwnedWriteHalf>,
}

fn gone() -> ServiceError {
    ServiceError::new(
        ErrorCode::AppNotRunning,
        "The link to Mirno has ended. Ask again in Mirno.",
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
        let answers = Arc::clone(&waiting);
        tokio::spawn(async move {
            while let Ok(Some(message)) = read::<FromServer>(&mut reader, most).await {
                let (id, answer) = match message {
                    FromServer::Answer { id, text } => (id, Ok(text)),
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
            most,
            writer: tokio::sync::Mutex::new(writer),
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

    /// Calls a tool and returns what a model may read.
    ///
    /// # Errors
    /// Returns the service's own error, or `APP_NOT_RUNNING` when the link has ended.
    pub async fn call(&self, call: ToolCall) -> Answer {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tell, told) = oneshot::channel();
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
            .ok_or_else(gone)?
            .insert(id, tell);
        if let Err(error) = self.send(&FromClient::Call { id, call }).await {
            if let Some(open) = &mut *self.waiting.lock().unwrap_or_else(PoisonError::into_inner) {
                open.remove(&id);
            }
            return Err(error);
        }
        told.await.map_err(|_| gone())?
    }

    #[cfg(unix)]
    async fn send(&self, message: &FromClient) -> Result<(), ServiceError> {
        write(&mut *self.writer.lock().await, message, self.most)
            .await
            .map_err(|error| match error.kind() {
                io::ErrorKind::FileTooLarge => {
                    ServiceError::new(ErrorCode::InvalidRequest, "This call is too long.")
                }
                _ => gone(),
            })
    }

    #[cfg(not(unix))]
    async fn send(&self, _message: &FromClient) -> Result<(), ServiceError> {
        Err(gone())
    }
}
