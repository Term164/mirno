//! What a system has to offer so that Mirno can start a program and end it with everything it
//! started. Unix has process groups for that and Windows has jobs.

#[cfg_attr(unix, path = "platform/unix.rs")]
#[cfg_attr(windows, path = "platform/windows.rs")]
mod imp;

pub(crate) use imp::{Program, can_run, command_line};

use std::{io, time::Duration};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout};

/// How often to look whether a program that was told to stop has left.
const LOOK_AGAIN: Duration = Duration::from_millis(10);

type Taken = (Option<ChildStdin>, Option<ChildStdout>, Option<ChildStderr>);

/// What goes in and out of a program.
pub(crate) struct Pipes {
    pub input: ChildStdin,
    pub output: ChildStdout,
    pub errors: ChildStderr,
}

impl Pipes {
    fn of(taken: Taken) -> io::Result<Self> {
        match taken {
            (Some(input), Some(output), Some(errors)) => Ok(Self {
                input,
                output,
                errors,
            }),
            _ => Err(io::Error::other("a pipe is missing")),
        }
    }
}
