//! A pipe that only this user can open, and a folder with the same rule that says where it is. See
//! [`crate::door`].

use crate::{
    door::{Door, Shown},
    wire::encode,
};
use interprocess::os::windows::{
    named_pipe::{
        PipeListenerOptions, pipe_mode,
        tokio::{PipeListener, RecvPipeStream, SendPipeStream},
    },
    security_descriptor::SecurityDescriptor,
};
use mirno_contracts::defaults;
use std::{
    ffi::OsStr,
    fs::{create_dir_all, read_dir, symlink_metadata},
    io,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{io::AsyncWriteExt, process::Command, sync::OnceCell};
use widestring::U16CString;

/// A program of the system that shows a window for a moment would startle a person.
const NO_WINDOW: u32 = 0x0800_0000;
/// How much can wait in a pipe, each way. The library would take 512 bytes.
const PIPE_BYTES: u32 = 64 * 1024;

pub(super) type Outgoing = SendPipeStream<pipe_mode::Bytes>;

/// Someone who connected.
pub(super) struct Caller {
    pub reader: RecvPipeStream<pipe_mode::Bytes>,
    pub writer: Outgoing,
    /// What the system says about the program, as in [`who_is`].
    pub program: Option<u32>,
}

/// A program is known by its number.
#[expect(clippy::unnecessary_wraps, reason = "elsewhere a program may be gone")]
pub(super) fn who_is(pid: u32) -> Option<u32> {
    Some(pid)
}

/// Runs a program that comes with Windows and returns what it printed.
async fn system(program: &str, arguments: &[&OsStr]) -> io::Result<String> {
    let root = std::env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?;
    let output = Command::new(PathBuf::from(root).join("System32").join(program))
        .args(arguments)
        .stdin(Stdio::null())
        .creation_flags(NO_WINDOW)
        .kill_on_drop(true)
        .output();
    let patience = Duration::from_millis(defaults().link.hello_timeout_ms);
    let output = tokio::time::timeout(patience, output)
        .await
        .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
    if !output.status.success() {
        return Err(io::Error::other(format!("{program} failed")));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The number Windows knows this user by, such as `S-1-5-21-1-2-3-1001`. Names can be in any
/// language and can be changed.
async fn this_user() -> io::Result<&'static str> {
    static KNOWN: OnceCell<String> = OnceCell::const_new();
    KNOWN.get_or_try_init(ask_who).await.map(String::as_str)
}

async fn ask_who() -> io::Result<String> {
    let arguments = ["/user", "/fo", "csv", "/nh"].map(OsStr::new);
    let printed = system("whoami.exe", &arguments).await?;
    printed
        .trim()
        .rsplit(',')
        .next()
        .map(|field| field.trim_matches('"'))
        .filter(|sid| sid.starts_with("S-1-"))
        .filter(|sid| {
            sid.chars()
                .all(|c| c.is_ascii_digit() || c == '-' || c == 'S')
        })
        .map(str::to_owned)
        .ok_or_else(|| io::Error::other("whoami did not name this user"))
}

/// Lets this user into the folder and what will be in it, and nobody else. A link in its place is
/// refused, because it could lead to a folder others can open.
pub(super) async fn private_folder(folder: &Path) -> io::Result<()> {
    match symlink_metadata(folder) {
        Ok(found) if found.is_dir() => {}
        Ok(_) => return Err(super::not_a_folder()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => create_dir_all(folder)?,
        Err(error) => return Err(error),
    }
    if entries_when_restricted(folder).await? != 1 {
        // Somebody added an entry by hand. What the folder gets from the one above it is less than
        // that, and it is taken away again right after.
        rights(folder, &["/reset", "/q"]).await?;
        if entries_when_restricted(folder).await? != 1 {
            return Err(io::Error::other(
                "the link folder could not be made private",
            ));
        }
    }
    // What is inside could have entries of its own too.
    if read_dir(folder)?.next().is_some() {
        rights(&folder.join("*"), &["/reset", "/t", "/q"]).await?;
    }
    Ok(())
}

async fn rights(of: &Path, arguments: &[&str]) -> io::Result<String> {
    let arguments = arguments.iter().map(OsStr::new);
    let all: Vec<_> = std::iter::once(of.as_os_str()).chain(arguments).collect();
    system("icacls.exe", &all).await
}

/// Takes away what the folder gets from the one above it and gives everything to this user. Returns
/// how many entries there are then, which is more than one if somebody added one by hand.
async fn entries_when_restricted(folder: &Path) -> io::Result<usize> {
    let only = format!("*{}:(OI)(CI)F", this_user().await?);
    rights(folder, &["/inheritance:r", "/grant:r", &only, "/q"]).await?;
    // Each entry is printed as a name and its rights.
    Ok(rights(folder, &[]).await?.matches(":(").count())
}

async fn answers(socket: &Path) -> bool {
    let Ok(door) = Door::read(socket) else {
        return false;
    };
    let link = &defaults().link;
    let patience = Duration::from_millis(link.hello_timeout_ms);
    let opened = tokio::time::timeout(patience, door.open(link.message_max_bytes)).await;
    matches!(opened, Ok(Ok(_)))
}

pub(super) struct Listener {
    pipe: PipeListener<pipe_mode::Bytes, pipe_mode::Bytes>,
    /// The first line for everyone who connects.
    proof: Vec<u8>,
}

impl Listener {
    /// Replaces the file of a run that ended without cleaning up. Only another Mirno can show the
    /// proof in it. Someone who merely took the name does not keep this one from starting.
    pub(super) async fn bind(socket: &Path) -> io::Result<Self> {
        match symlink_metadata(socket) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
            Ok(found) if !found.is_file() => return Err(super::not_a_socket()),
            Ok(_) => {
                if answers(socket).await {
                    return Err(super::in_use());
                }
                std::fs::remove_file(socket)?;
            }
        }
        let door = Door::new();
        // A protected list with one entry: everything for this user.
        let rule = format!("D:P(A;;GA;;;{})", this_user().await?);
        let rule = U16CString::from_str(rule).map_err(io::Error::other)?;
        // The system refuses the name if there is a pipe with it already.
        let pipe = PipeListenerOptions::new()
            .path(door.pipe.as_str())
            .accept_remote(false)
            .input_buffer_size_hint(PIPE_BYTES)
            .output_buffer_size_hint(PIPE_BYTES)
            .security_descriptor(Some(SecurityDescriptor::deserialize(&rule)?))
            .create_tokio_duplex::<pipe_mode::Bytes>()?;
        let shown = Shown {
            proof: door.proof.clone(),
        };
        let proof = encode(&shown, defaults().link.message_max_bytes)?;
        door.write(socket)?;
        Ok(Self { pipe, proof })
    }

    pub(super) async fn accept(&mut self) -> io::Result<Caller> {
        let stream = self.pipe.accept().await?;
        let program = stream.client_process_id().ok().and_then(who_is);
        let (reader, mut writer) = stream.split();
        // It fits into the pipe, so this does not wait for the caller. One that has left already
        // is found out when it is read from.
        let _ = writer.write_all(&self.proof).await;
        Ok(Caller {
            reader,
            writer,
            program,
        })
    }
}
