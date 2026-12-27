use super::{LOOK_AGAIN, Pipes};
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};
use std::{io, path::Path};
use tokio::process::{Child, Command};

/// Whether the file is a program that this user can start.
pub(crate) fn can_run(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The program as a person types it into a shell. Below their home it is `~`, which a shell only
/// reads outside quotes.
pub(crate) fn command_line(program: &Path, home: Option<&Path>) -> String {
    let below_home = home
        .and_then(|home| program.strip_prefix(home).ok())
        .map(|rest| format!("~/{}", rest.display()));
    let plain = |text: &str| {
        text.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-~+".contains(c))
    };
    let whole = program.display().to_string();
    match below_home {
        Some(short) if plain(&short) => short,
        _ if plain(&whole) => whole,
        _ => format!("'{}'", whole.replace('\'', r"'\''")),
    }
}

/// A program in a process group of its own.
pub(crate) struct Program {
    child: Child,
}

impl Program {
    pub(crate) fn start(mut command: Command) -> io::Result<(Self, Pipes)> {
        let mut program = Self {
            child: command.process_group(0).spawn()?,
        };
        let child = &mut program.child;
        let pipes = Pipes::of((child.stdin.take(), child.stdout.take(), child.stderr.take()))?;
        Ok((program, pipes))
    }

    /// Whether a program is this one or was started by it, asked as [`mirno_link::who_is`] knows it.
    pub(crate) fn family(&self) -> impl Fn(u32) -> bool + Send + Sync + 'static {
        let group = self.child.id();
        move |caller| Some(caller) == group
    }

    /// Returns when the program has left. It is only looked at and not waited for, because its
    /// number has to stay taken until the rest of its group has been ended.
    pub(crate) async fn left(&mut self) {
        let Some(program) = self.group() else {
            return;
        };
        let look = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        while matches!(waitid(WaitId::Pid(program), look), Ok(None)) {
            tokio::time::sleep(LOOK_AGAIN).await;
        }
    }

    /// Asks the program and all it started to stop.
    pub(crate) fn ask_to_stop(&self) {
        self.signal(Signal::TERM);
    }

    /// Ends what is left of it and of all it started, and then lets the system forget it.
    pub(crate) async fn end(&mut self) {
        self.signal(Signal::KILL);
        let _ = self.child.wait().await;
    }

    /// Empty once the program has been waited for, so its number is never used after the system may
    /// have given it to another.
    fn group(&self) -> Option<Pid> {
        self.child
            .id()
            .and_then(|id| Pid::from_raw(id.cast_signed()))
    }

    fn signal(&self, signal: Signal) {
        if let Some(group) = self.group() {
            let _ = kill_process_group(group, signal);
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.signal(Signal::KILL);
    }
}
