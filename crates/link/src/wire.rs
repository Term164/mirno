//! One JSON message per line.

use mirno_contracts::{ServiceError, ToolCall, ViewPage, ViewRequest, ViewTicket};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Bumped on any incompatible change. The MCP server and the app can be of different versions.
pub(crate) const LINK_VERSION: u32 = 3;

/// Has no `Debug`, because it can hold a key.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum FromClient {
    Hello {
        version: u32,
        key: String,
    },
    Call {
        id: u64,
        call: ToolCall,
    },
    /// Asked by a view and never by a model.
    View {
        id: u64,
        request: ViewRequest,
    },
    /// Nobody waits for the answer any more.
    Cancel {
        id: u64,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum FromServer {
    Welcome,
    Refused {
        error: ServiceError,
    },
    Answer {
        id: u64,
        text: String,
        ticket: Option<ViewTicket>,
    },
    Page {
        id: u64,
        page: Box<ViewPage>,
    },
    Failed {
        id: u64,
        error: ServiceError,
    },
}

/// The next message, or `None` when the other side has closed. A line over `most` bytes is an
/// error, so a caller cannot make Mirno hold any amount of text.
pub(crate) async fn read<T: DeserializeOwned>(
    from: &mut (impl AsyncBufRead + Unpin),
    most: usize,
) -> io::Result<Option<T>> {
    let mut line = Vec::new();
    let limit = u64::try_from(most).unwrap_or(u64::MAX);
    let read = from.take(limit).read_until(b'\n', &mut line).await?;
    if read == 0 {
        return Ok(None);
    }
    if line.last() != Some(&b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "a message was cut off or too long",
        ));
    }
    // The cause can quote the message, so it is left out.
    serde_json::from_slice(&line)
        .map(Some)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "a message was not understood"))
}

/// Refuses a message the other side would not read, with `FileTooLarge` and before anything is
/// sent, so the connection stays usable.
pub(crate) fn encode(message: &impl Serialize, most: usize) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(message).map_err(io::Error::other)?;
    line.push(b'\n');
    if line.len() > most {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(line)
}

pub(crate) async fn write(
    to: &mut (impl AsyncWrite + Unpin),
    message: &impl Serialize,
    most: usize,
) -> io::Result<()> {
    // Nothing here keeps a part back, so there is nothing to flush. On Windows a flush waits until
    // the other side has read everything.
    to.write_all(&encode(message, most)?).await
}
