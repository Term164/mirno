//! Which systems can run an agent. Mirno ends a program and everything it started by signalling
//! the process group of the program, and only Unix has one. Nothing else here is decided by the
//! system.

use std::path::Path;
use tokio::process::{Child, Command};

pub(crate) const SUPPORTED: bool = cfg!(unix);

/// What a person is told on a system where no agent can work.
pub(crate) const UNSUPPORTED: &str =
    "Mirno cannot end everything an agent starts on this system yet.";

/// Whether the file is a program that this user can start.
pub(crate) fn can_run(file: &Path) -> bool {
    imp::can_run(file)
}

/// Puts the program in a group of its own, so that it can be ended together with what it starts.
pub(crate) fn in_own_group(command: &mut Command) {
    imp::in_own_group(command);
}

/// Gives the program a moment to leave. It is only looked at and not waited for, because its
/// number has to stay taken until the rest of its group has been ended.
pub(crate) async fn leaves(child: &Child) -> bool {
    imp::leaves(child).await
}

/// Asks the program and all it started to stop, or makes them. `child.id()` is empty once the
/// program has been waited for, so its number is never used after the system may have given it to
/// another.
pub(crate) fn signal(child: &Child, force: bool) {
    imp::signal(child, force);
}

#[cfg(unix)]
mod imp {
    use super::{Child, Command, Path};
    use mirno_contracts::defaults;
    use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};
    use std::time::Duration;

    /// How often to look whether a program that was told to stop has left.
    const LOOK_AGAIN: Duration = Duration::from_millis(10);

    pub(super) fn can_run(file: &Path) -> bool {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }

    pub(super) fn in_own_group(command: &mut Command) {
        command.process_group(0);
    }

    pub(super) async fn leaves(child: &Child) -> bool {
        let Some(program) = child.id().and_then(|id| Pid::from_raw(id.cast_signed())) else {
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

    pub(super) fn signal(child: &Child, force: bool) {
        let group = child.id().and_then(|id| Pid::from_raw(id.cast_signed()));
        if let Some(group) = group {
            let signal = if force { Signal::KILL } else { Signal::TERM };
            let _ = kill_process_group(group, signal);
        }
    }
}

/// No program is started here, because [`SUPPORTED`] is false, so there is nothing to end.
#[cfg(not(unix))]
mod imp {
    use super::{Child, Command, Path};

    pub(super) fn can_run(file: &Path) -> bool {
        file.is_file()
    }

    pub(super) fn in_own_group(_command: &mut Command) {}

    pub(super) async fn leaves(_child: &Child) -> bool {
        true
    }

    pub(super) fn signal(_child: &Child, _force: bool) {}
}
