//! A program that runs for one answer. It gets a short list of environment variables, and it ends
//! together with everything it started.

use super::program::search_path;
use crate::platform::{Pipes, Program};
use mirno_contracts::{defaults, defaults::LiveAgent};
use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{ChildStdin, ChildStdout, Command},
};

pub(super) struct Launch<'a> {
    pub program: &'a Path,
    /// Whose program it is, and so which variables of the person's environment it gets.
    pub agent: &'a LiveAgent,
    pub arguments: Vec<OsString>,
    pub folder: &'a Path,
    /// Where the program and what it needs are found.
    pub search: &'a [PathBuf],
    /// Set on top of the variables every program gets.
    pub variables: Vec<(&'static str, OsString)>,
}

impl Launch<'_> {
    /// The variables of the person's environment that the program gets: those of every program,
    /// and its own.
    pub(super) fn inherited(&self) -> impl Iterator<Item = &String> {
        defaults()
            .agents
            .environment
            .iter()
            .chain(&self.agent.environment)
    }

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
        for name in self.inherited() {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        for (name, value) in &self.variables {
            command.env(name, value);
        }
        command
    }

    /// Runs a short question such as `--version` to its end and returns what it printed.
    pub(super) async fn ask(self) -> io::Result<String> {
        self.start()?.read_all().await
    }

    /// The same for a program that takes its question as a line of input.
    pub(super) async fn ask_with(self, line: &str) -> io::Result<String> {
        let mut running = self.start()?;
        running.say(line).await?;
        running.read_all().await
    }

    pub(super) fn start(self) -> io::Result<Running> {
        Running::start(self.command())
    }
}

pub(super) struct Running {
    program: Program,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    /// The part of the next line that has arrived.
    line: Vec<u8>,
}

impl Running {
    fn start(command: Command) -> io::Result<Self> {
        let (program, pipes) = Program::start(command)?;
        let Pipes {
            input,
            output,
            mut errors,
        } = pipes;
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
            program,
            input: Some(input),
            output: BufReader::new(output),
            line: Vec::new(),
        })
    }

    /// Tells the program that nothing more comes, and returns what it prints until it is done.
    async fn read_all(mut self) -> io::Result<String> {
        drop(self.input.take());
        let most = u64::try_from(defaults().agents.message_max_bytes).unwrap_or(u64::MAX);
        let mut text = String::new();
        let limit = Duration::from_millis(defaults().agents.probe_timeout_ms);
        let read = async {
            (&mut self.output)
                .take(most)
                .read_to_string(&mut text)
                .await?;
            Ok::<_, io::Error>(())
        };
        match tokio::time::timeout(limit, read).await {
            Ok(result) => {
                self.finish().await;
                result?;
                Ok(text)
            }
            Err(_) => {
                self.end().await;
                Err(io::Error::new(io::ErrorKind::TimedOut, "no answer in time"))
            }
        }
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

    /// Whether a program is this one or was started by it, asked as [`mirno_link::who_is`] knows it.
    pub(super) fn family(&self) -> impl Fn(u32) -> bool + Send + Sync + 'static {
        self.program.family()
    }

    /// Lets a program that is done leave by itself, and ends it when it does not. What it started
    /// and left behind is ended too.
    pub(super) async fn finish(mut self) {
        drop(self.input.take());
        if self.leaves().await {
            self.program.end().await;
        } else {
            self.end().await;
        }
    }

    /// Asks the program and all it started to stop, then makes them.
    pub(super) async fn end(&mut self) {
        self.program.ask_to_stop();
        drop(self.input.take());
        self.leaves().await;
        self.program.end().await;
    }

    /// Gives the program a moment to leave.
    async fn leaves(&mut self) -> bool {
        let grace = Duration::from_millis(defaults().agents.stop_grace_ms);
        tokio::time::timeout(grace, self.program.left())
            .await
            .is_ok()
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::{
        super::test_programs::{ends, is_running, shell},
        *,
    };
    use mirno_link::who_is;

    fn start(script: &str) -> Running {
        let folder = std::env::temp_dir();
        let shell = shell(script);
        Launch {
            program: &shell.program,
            agent: &defaults().agents.claude_code,
            arguments: shell.arguments,
            folder: &folder,
            search: &shell.search,
            variables: Vec::new(),
        }
        .start()
        .unwrap()
    }

    /// One that prints the number of a program it started, and then waits for a line.
    async fn parent() -> (Running, String) {
        let mut running = start(if cfg!(windows) {
            "$c = Start-Process ping.exe '-n 60 127.0.0.1' -NoNewWindow -PassThru -RedirectStandardOutput NUL; \
             $c.Id; [void][Console]::In.ReadLine()"
        } else {
            "sleep 60 >/dev/null & echo $!; read -r go"
        });
        let child = running.hear().await.unwrap().unwrap().trim().to_owned();
        assert!(is_running(&child), "{child}");
        (running, child)
    }

    #[tokio::test]
    async fn a_line_that_was_given_up_half_way_is_read_to_its_end() {
        let mut running = start(if cfg!(windows) {
            "[Console]::Out.Write('first '); [void][Console]::In.ReadLine(); 'half'; 'next'"
        } else {
            "printf 'first '; IFS= read -r go; echo 'half'; echo 'next'"
        });
        while running.line.is_empty() {
            let short = Duration::from_millis(20);
            assert!(tokio::time::timeout(short, running.hear()).await.is_err());
        }
        running.say("go").await.unwrap();
        let line = running.hear().await.unwrap().unwrap();
        assert_eq!(line.trim_end(), "first half");
        let line = running.hear().await.unwrap().unwrap();
        assert_eq!(line.trim_end(), "next");
        assert_eq!(running.hear().await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_line_without_an_end_is_refused() {
        let most = defaults().agents.message_max_bytes + 1;
        let mut running = start(&if cfg!(windows) {
            format!("[Console]::Out.Write([string]::new('a', {most}))")
        } else {
            format!("head -c {most} /dev/zero | tr '\\0' a")
        });
        let error = running.hear().await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn a_program_is_ended_with_what_it_started() {
        let (mut running, child) = parent().await;
        running.end().await;
        assert!(ends(&child).await);
    }

    #[tokio::test]
    async fn what_a_program_left_behind_is_ended() {
        let (mut running, child) = parent().await;
        running.say("go").await.unwrap();
        running.finish().await;
        assert!(ends(&child).await);
    }

    #[tokio::test]
    async fn a_program_that_is_dropped_is_ended_with_what_it_started() {
        let (running, child) = parent().await;
        drop(running);
        assert!(ends(&child).await);
    }

    #[tokio::test]
    async fn only_a_program_and_what_it_started_are_its_family() {
        let (mut running, child) = parent().await;
        let family = running.family();
        let asked = |pid: &str| who_is(pid.parse().unwrap()).is_some_and(&family);
        assert!(asked(&child));
        assert!(!asked(&std::process::id().to_string()));
        running.end().await;
        assert!(!asked(&child));
    }
}
