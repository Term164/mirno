//! One connection, from the greeting to its end. The same on every system.

use super::{
    Admission, Family, Holder, Keys,
    platform::{Caller, Outgoing},
};
use crate::{
    KeyDigest, Limited, Place, ToolHost,
    wire::{FromClient, FromServer, LINK_VERSION, read, write},
};
use mirno_contracts::{ErrorCode, ServiceError, ToolCall, ViewRequest, defaults::Link};
use std::{
    collections::HashMap,
    io,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use tokio::{
    io::{AsyncBufRead, AsyncWrite, BufReader},
    sync::{Mutex, OwnedSemaphorePermit, Semaphore, oneshot, watch},
    task::JoinSet,
};

fn refuse(code: ErrorCode, message: &str) -> FromServer {
    FromServer::Refused {
        error: ServiceError::new(code, message),
    }
}

fn unknown_key(keys: &Keys) -> FromServer {
    if keys.complete.load(Ordering::SeqCst) {
        return not_accepted();
    }
    refuse(
        ErrorCode::AppNotRunning,
        "Mirno is starting or closing. Try again in a moment.",
    )
}

fn not_accepted() -> FromServer {
    refuse(
        ErrorCode::NotPaired,
        "Mirno does not accept this key. It was used, has ended or is for another program.",
    )
}

/// A caller that was let in.
struct Visit {
    host: Arc<dyn ToolHost>,
    ended: watch::Receiver<bool>,
    /// The places a paired program takes up.
    _places: Vec<OwnedSemaphorePermit>,
}

async fn greeting(
    reader: &mut (impl AsyncBufRead + Unpin),
    limits: &Link,
) -> io::Result<Result<KeyDigest, FromServer>> {
    let hello = read::<FromClient>(reader, limits.message_max_bytes);
    let hello = tokio::time::timeout(Duration::from_millis(limits.hello_timeout_ms), hello)
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "no greeting came"))??;
    let Some(FromClient::Hello { version, key }) = hello else {
        return Ok(Err(refuse(
            ErrorCode::PermissionDenied,
            "Mirno needs a key first.",
        )));
    };
    if version != LINK_VERSION {
        return Ok(Err(refuse(
            ErrorCode::UnsupportedProtocol,
            "This program and Mirno are of different versions. Use the one that came with Mirno.",
        )));
    }
    Ok(Ok(KeyDigest::of(&key)))
}

async fn admit(
    key: &KeyDigest,
    peer: Option<u32>,
    keys: &Keys,
    limits: &Link,
) -> Result<Visit, FromServer> {
    let Admission { holder, ended } = keys.get(key).ok_or_else(|| unknown_key(keys))?;
    match holder {
        Holder::Started { host, owner } => {
            // This copy would keep the pass from ending while the program is still unknown.
            drop(ended);
            let ended = admit_started(key, peer, owner, keys, limits).await?;
            Ok(Visit {
                host,
                ended,
                _places: Vec::new(),
            })
        }
        Holder::Paired { guest, places } => {
            let places = places
                .map(Semaphore::try_acquire_owned)
                .into_iter()
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| {
                    refuse(
                        ErrorCode::Busy,
                        "Too many connections to Mirno are open. Close a session in this program, then try again.",
                    )
                })?;
            let host = guest
                .arrive()
                .await
                .map_err(|error| FromServer::Refused { error })?;
            Ok(Visit {
                host,
                ended,
                _places: places,
            })
        }
    }
}

/// The key of a program Mirno started opens one connection, for the program it was handed to.
/// Other programs of this user can read the environment it is passed in. Showing it does not help
/// them, and does not use it up.
async fn admit_started(
    key: &KeyDigest,
    peer: Option<u32>,
    mut owner: watch::Receiver<Option<Family>>,
    keys: &Keys,
    limits: &Link,
) -> Result<watch::Receiver<bool>, FromServer> {
    let patience = Duration::from_millis(limits.hello_timeout_ms);
    let handed = tokio::time::timeout(patience, owner.wait_for(Option::is_some)).await;
    let family = match handed {
        Ok(Ok(family)) => family.clone(),
        _ => None,
    };
    let belongs = family
        .zip(peer)
        .is_some_and(|(includes, peer)| includes(peer));
    if !belongs {
        tracing::warn!("a program that a key was not made for tried to use it");
        return Err(not_accepted());
    }
    keys.take(key)
        .map(|admission| admission.ended)
        .ok_or_else(not_accepted)
}

pub(super) async fn serve(caller: Caller, keys: &Keys, limits: &Link) -> io::Result<()> {
    let most = limits.message_max_bytes;
    let Caller {
        reader,
        mut writer,
        program: peer,
    } = caller;
    let mut reader = BufReader::new(reader);
    let visit = match greeting(&mut reader, limits).await? {
        Ok(key) => admit(&key, peer, keys, limits).await,
        Err(refusal) => Err(refusal),
    };
    let Visit {
        host,
        mut ended,
        _places,
    } = match visit {
        Ok(visit) => visit,
        Err(refusal) => return write(&mut writer, &refusal, most).await,
    };
    let result = async {
        write(&mut writer, &FromServer::Welcome, most).await?;
        let mut calls = Calls::new(Arc::clone(&host), writer, limits);
        let result = tokio::select! {
            _ = ended.wait_for(|over| *over) => Ok(()),
            result = calls.take(&mut reader) => result,
        };
        // Waits until each call has really stopped.
        calls.running.shutdown().await;
        result
    }
    .await;
    host.left().await;
    // `ended` is dropped only now, which is what taking the key back waits for.
    drop(ended);
    result
}

/// An answer that is too long is replaced by an error. Sending it would end the link, and with it
/// every other call.
async fn deliver(
    writer: &mut (impl AsyncWrite + Unpin),
    id: u64,
    answer: &FromServer,
    most: usize,
) -> io::Result<()> {
    match write(writer, answer, most).await {
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => {
            let error = ServiceError::new(
                ErrorCode::InvalidRequest,
                "The answer is too long to pass on. Ask for less, for example fewer columns.",
            );
            write(writer, &FromServer::Failed { id, error }, most).await
        }
        result => result,
    }
}

/// What a connection can ask for.
enum Asked {
    Call(ToolCall),
    View(ViewRequest),
}

impl Asked {
    async fn answer(self, place: &Place, id: u64) -> FromServer {
        let answer = match self {
            Self::Call(call) => place.call(call).await.map(|output| FromServer::Answer {
                id,
                text: output.text,
                ticket: output.ticket,
            }),
            Self::View(request) => place.view(request).await.map(|page| FromServer::Page {
                id,
                page: Box::new(page),
            }),
        };
        answer.unwrap_or_else(|error| FromServer::Failed { id, error })
    }
}

/// The calls of one connection.
struct Calls {
    limited: Arc<Limited>,
    writer: Arc<Mutex<Outgoing>>,
    running: JoinSet<()>,
    /// Drops the call when it is sent. An answer that is being written is still finished, because
    /// half a line would end the link.
    cancel: HashMap<u64, oneshot::Sender<()>>,
    most: usize,
}

impl Calls {
    fn new(host: Arc<dyn ToolHost>, writer: Outgoing, limits: &Link) -> Self {
        Self {
            limited: Limited::new(host, limits),
            writer: Arc::new(Mutex::new(writer)),
            running: JoinSet::new(),
            cancel: HashMap::new(),
            most: limits.message_max_bytes,
        }
    }

    /// Reads until the other side leaves or breaks the rules.
    async fn take(&mut self, reader: &mut (impl AsyncBufRead + Unpin)) -> io::Result<()> {
        while let Some(message) = read::<FromClient>(reader, self.most).await? {
            match message {
                FromClient::Call { id, call } => self.start(id, Asked::Call(call)).await?,
                FromClient::View { id, request } => self.start(id, Asked::View(request)).await?,
                FromClient::Cancel { id } => {
                    if let Some(cancel) = self.cancel.remove(&id) {
                        let _ = cancel.send(());
                    }
                }
                FromClient::Hello { .. } => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "a second greeting came",
                    ));
                }
            }
        }
        Ok(())
    }

    async fn start(&mut self, id: u64, asked: Asked) -> io::Result<()> {
        while self.running.try_join_next().is_some() {}
        self.cancel.retain(|_, cancel| !cancel.is_closed());
        // A call beyond the limit is refused here, and the refusal is written before the next
        // message is read. A program that does not read its answers is held back by that.
        let place = match self.limited.reserve() {
            Ok(place) => place,
            Err(error) => {
                let refusal = FromServer::Failed { id, error };
                return write(&mut *self.writer.lock().await, &refusal, self.most).await;
            }
        };
        let writer = Arc::clone(&self.writer);
        let most = self.most;
        let (cancel, cancelled) = oneshot::channel();
        self.cancel.insert(id, cancel);
        self.running.spawn(async move {
            let answer = tokio::select! {
                Ok(()) = cancelled => return,
                answer = asked.answer(&place, id) => answer,
            };
            if let Err(error) = deliver(&mut *writer.lock().await, id, &answer, most).await {
                tracing::debug!(%error, "an answer could not be delivered");
            }
        });
        Ok(())
    }
}
