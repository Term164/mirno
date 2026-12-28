use super::{LOOK_AGAIN, Pipes};
use process_wrap::tokio::{
    ChildWrapper, CommandWrap, CommandWrapper, CreationFlags, JobObject, KillOnDrop,
};
use std::{fmt, io, path::Path, sync::Arc};
use tokio::process::{Child, Command};
use win32job::Job;

/// Mirno has no console, so a program that needs one would open a window of its own.
const NO_WINDOW: u32 = 0x0800_0000;

/// Whether the file is a program that this user can start. Batch files are left out: they are run
/// by another program, which reads the arguments in its own way.
pub(crate) fn can_run(file: &Path) -> bool {
    let program = file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    program && file.is_file()
}

/// PowerShell takes each of these for the end of a text in single quotes. Two of them stand for one.
const QUOTES: [char; 5] = ['\'', '\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}'];

/// The program as a person types it into PowerShell.
pub(crate) fn command_line(program: &Path, _home: Option<&Path>) -> String {
    let whole = program.display().to_string();
    let plain = |c: char| c.is_ascii_alphanumeric() || r"\/:._-+".contains(c);
    if whole.chars().all(plain) {
        return whole;
    }
    let mut quoted = String::from("& '");
    for c in whole.chars() {
        quoted.push(c);
        if QUOTES.contains(&c) {
            quoted.push(c);
        }
    }
    quoted.push('\'');
    quoted
}

/// Writes down who belongs to the program, before it runs its first step. Everything a member
/// starts is a member too, and none can leave.
struct Members(Arc<Job>);

impl fmt::Debug for Members {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Members").finish_non_exhaustive()
    }
}

impl CommandWrapper for Members {
    fn post_spawn(
        &mut self,
        _command: &mut Command,
        child: &mut Child,
        _core: &CommandWrap,
    ) -> io::Result<()> {
        let program = child.raw_handle().ok_or(io::ErrorKind::NotFound)?;
        self.0
            .assign_process(program as isize)
            .map_err(io::Error::other)
    }
}

/// A program in a job of its own. The system ends everything in the job when Mirno closes it, also
/// when Mirno itself crashes.
pub(crate) struct Program {
    child: Box<dyn ChildWrapper>,
    members: Arc<Job>,
}

impl Program {
    pub(crate) fn start(command: Command) -> io::Result<(Self, Pipes)> {
        let members = Arc::new(Job::create().map_err(io::Error::other)?);
        let mut command = CommandWrap::from(command);
        // The job makes the program wait until it has been put into it.
        command
            .wrap(KillOnDrop)
            .wrap(CreationFlags(NO_WINDOW))
            .wrap(JobObject)
            .wrap(Members(Arc::clone(&members)));
        let mut program = Self {
            child: command.spawn()?,
            members,
        };
        let child = &mut program.child;
        let taken = (
            child.stdin().take(),
            child.stdout().take(),
            child.stderr().take(),
        );
        let pipes = Pipes::of(taken)?;
        Ok((program, pipes))
    }

    /// Whether a program is this one or was started by it, asked as [`mirno_link::who_is`] knows it.
    pub(crate) fn family(&self) -> impl Fn(u32) -> bool + Send + Sync + 'static {
        let members = Arc::clone(&self.members);
        move |pid| {
            let now = members.query_process_id_list().unwrap_or_default();
            usize::try_from(pid).is_ok_and(|pid| now.contains(&pid))
        }
    }

    /// Returns when the program has left, whether or not something it started is still there.
    pub(crate) async fn left(&mut self) {
        while matches!(self.child.inner_mut().try_wait(), Ok(None)) {
            tokio::time::sleep(LOOK_AGAIN).await;
        }
    }

    /// Windows has no request that a program without a window would get. The end of its input tells
    /// it that nothing more comes.
    pub(crate) fn ask_to_stop(&self) {}

    /// Ends what is left of it and of all it started, and waits until they are gone.
    pub(crate) async fn end(&mut self) {
        let _ = self.child.start_kill();
        let _ = self.child.wait().await;
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}
