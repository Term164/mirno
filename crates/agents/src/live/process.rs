//! A program that runs for one answer. It gets a short list of environment variables, and it ends
//! together with everything it started.

use super::program::search_path;
use mirno_contracts::defaults;
use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
};

/// How often to look whether a program that was told to stop has left.
#[cfg(unix)]
const LOOK_AGAIN: Duration = Duration::from_millis(10);

pub(super) struct Launch<'a> {
    pub program: &'a Path,
    pub arguments: Vec<OsString>,
    pub folder: &'a Path,
    /// Where the program and what it needs are found.
    pub search: &'a [PathBuf],
    /// Set on top of the variables every program gets.
    pub variables: Vec<(&'static str, OsString)>,
}

impl Launch<'_> {
    fn command(&self) -> Command {
        let mut command = Command::new(self.program);
        command
            .args(&self.arguments)
            .current_dir(self.folder)
            .env_clear()
            .env("PATH", search_path(self.program, self.search))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for name in &defaults().agents.environment {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        for (name, value) in &self.variables {
            command.env(name, value);
        }
        #[cfg(unix)]
        command.process_group(0);
        command
    }

    /// Runs a short question such as `--version` to its end and returns what it printed.
    pub(super) async fn ask(self) -> io::Result<String> {
        let mut running = Running::start(self.command())?;
        drop(running.input.take());
        let most = u64::try_from(defaults().agents.message_max_bytes).unwrap_or(u64::MAX);
        let mut text = String::new();
        let limit = Duration::from_millis(defaults().agents.probe_timeout_ms);
        let read = async {
            (&mut running.output)
                .take(most)
                .read_to_string(&mut text)
                .await?;
            Ok::<_, io::Error>(())
        };
        match tokio::time::timeout(limit, read).await {
            Ok(result) => {
                running.finish().await;
                result?;
                Ok(text)
            }
            Err(_) => {
                running.end().await;
                Err(io::Error::new(io::ErrorKind::TimedOut, "no answer in time"))
            }
        }
    }

    pub(super) fn start(self) -> io::Result<Running> {
        Running::start(self.command())
    }
}

pub(super) struct Running {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    /// The part of the next line that has arrived.
    line: Vec<u8>,
}

impl Running {
    fn start(mut command: Command) -> io::Result<Self> {
        let mut child = command.spawn()?;
        let missing = || io::Error::other("a pipe is missing");
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().ok_or_else(missing)?);
        let mut errors = child.stderr.take().ok_or_else(missing)?;
        // Read all the time, or a program that prints a lot would stand still. It can hold
        // anything, so only its size is logged.
        tokio::spawn(async move {
            let size = tokio::io::copy(&mut errors, &mut tokio::io::sink()).await;
            tracing::debug!(
                bytes = size.unwrap_or_default(),
                "a program wrote diagnostics"
            );
        });
        Ok(Self {
            child,
            input,
            output,
            line: Vec::new(),
        })
    }

    pub(super) async fn say(&mut self, line: &str) -> io::Result<()> {
        let input = self.input.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
        input.write_all(line.as_bytes()).await?;
        input.write_all(b"\n").await?;
        input.flush().await
    }

    /// The next line, or `None` at the end. Nothing is lost when this is dropped half way: the next
    /// call goes on from there.
    pub(super) async fn hear(&mut self) -> io::Result<Option<String>> {
        let invalid = |what: &str| io::Error::new(io::ErrorKind::InvalidData, what);
        let room = defaults()
            .agents
            .message_max_bytes
            .saturating_sub(self.line.len());
        (&mut self.output)
            .take(u64::try_from(room).unwrap_or(u64::MAX))
            .read_until(b'\n', &mut self.line)
            .await?;
        if self.line.len() >= defaults().agents.message_max_bytes {
            return Err(invalid("a line is too long"));
        }
        let line = String::from_utf8(std::mem::take(&mut self.line))
            .map_err(|_| invalid("a line is not text"))?;
        Ok((!line.is_empty()).then_some(line))
    }

    /// The number of the program and of its process group.
    pub(super) fn group(&self) -> Option<u32> {
        self.child.id()
    }

    /// Lets a program that is done leave by itself, and ends it when it does not. What it started
    /// and left behind is ended too.
    pub(super) async fn finish(mut self) {
        drop(self.input.take());
        if self.leaves().await {
            self.clear().await;
        } else {
            self.end().await;
        }
    }

    /// Asks the program and all it started to stop, then makes them.
    pub(super) async fn end(&mut self) {
        self.signal(false);
        self.leaves().await;
        self.clear().await;
    }

    /// Ends what is left of the group, and then lets the system forget the program.
    async fn clear(&mut self) {
        self.signal(true);
        let _ = self.child.wait().await;
    }

    /// Gives the program a moment to leave. It is only looked at and not waited for, because its
    /// number has to stay taken until the rest of its group has been ended.
    #[cfg(unix)]
    async fn leaves(&mut self) -> bool {
        use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};
        let Some(program) = self
            .child
            .id()
            .and_then(|id| Pid::from_raw(id.cast_signed()))
        else {
            return true;
        };
        let look = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        let left = async {
            while matches!(waitid(WaitId::Pid(program), look), Ok(None)) {
                tokio::time::sleep(LOOK_AGAIN).await;
            }
        };
        let grace = Duration::from_millis(defaults().agents.stop_grace_ms);
        tokio::time::timeout(grace, left).await.is_ok()
    }

    #[cfg(not(unix))]
    async fn leaves(&mut self) -> bool {
        let grace = Duration::from_millis(defaults().agents.stop_grace_ms);
        tokio::time::timeout(grace, self.child.wait()).await.is_ok()
    }

    /// `child.id()` is empty once the program has been waited for, so its number is never used
    /// after the system may have given it to another.
    #[cfg(unix)]
    fn signal(&mut self, force: bool) {
        use rustix::process::{Pid, Signal, kill_process_group};
        let group = self
            .child
            .id()
            .and_then(|id| Pid::from_raw(id.cast_signed()));
        if let Some(group) = group {
            let signal = if force { Signal::KILL } else { Signal::TERM };
            let _ = kill_process_group(group, signal);
        }
    }

    #[cfg(not(unix))]
    fn signal(&mut self, _force: bool) {
        let _ = self.child.start_kill();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.signal(true);
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Running {
        let folder = std::env::temp_dir();
        Launch {
            program: Path::new("/bin/sh"),
            arguments: vec!["-c".into(), script.into()],
            folder: &folder,
            search: &["/usr/bin".into(), "/bin".into()],
            variables: Vec::new(),
        }
        .start()
        .unwrap()
    }

    #[tokio::test]
    async fn a_line_that_was_given_up_half_way_is_read_to_its_end() {
        let mut running = shell("printf 'first '; IFS= read -r go; echo 'half'; echo 'next'");
        while running.line.is_empty() {
            let short = Duration::from_millis(20);
            assert!(tokio::time::timeout(short, running.hear()).await.is_err());
        }
        running.say("go").await.unwrap();
        assert_eq!(running.hear().await.unwrap().unwrap(), "first half\n");
        assert_eq!(running.hear().await.unwrap().unwrap(), "next\n");
        assert_eq!(running.hear().await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_line_without_an_end_is_refused() {
        let most = defaults().agents.message_max_bytes;
        let mut running = shell(&format!("head -c {} /dev/zero | tr '\\0' a", most + 1));
        let error = running.hear().await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
}
