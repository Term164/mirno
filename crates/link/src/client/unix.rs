use super::{Answer, Client, ConnectError, Reply, Waiting};
use crate::wire::{FromClient, FromServer, LINK_VERSION, read, write};
use mirno_contracts::Defaults;
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex, PoisonError, atomic::AtomicU64},
    time::Duration,
};
use tokio::{
    io::{AsyncWriteExt, BufReader},
    sync::mpsc,
};

pub(super) async fn connect(
    socket: &Path,
    key: &str,
    defaults: &Defaults,
) -> Result<Client, ConnectError> {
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
    Ok(Client {
        waiting,
        next: AtomicU64::new(0),
        outgoing,
        most,
    })
}
