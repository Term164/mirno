use std::{
    path::{Path, PathBuf},
    sync::{PoisonError, RwLock},
};

/// The program a person picked for a provider, instead of the one Mirno finds.
#[derive(Default)]
pub struct ProgramChoice(RwLock<Choice>);

#[derive(Clone, Default)]
pub(crate) struct Choice {
    /// `None` when Mirno looks for the program.
    pub program: Option<PathBuf>,
    /// The choice changed, and what it leads to was not found ready since.
    pub unchecked: bool,
}

impl ProgramChoice {
    /// Whether the file is a program that this user can start.
    #[must_use]
    pub fn accepts(file: &Path) -> bool {
        file.is_absolute() && can_run(file)
    }

    /// `None` lets Mirno look for the program. A program that is gone is kept, so that Mirno says
    /// so and does not start another one in its place. No question goes to the program until
    /// [`Self::found_ready`].
    pub fn set(&self, program: Option<PathBuf>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = Choice {
            program,
            unchecked: true,
        };
    }

    /// Mirno looked at the program and it can answer.
    pub fn found_ready(&self) {
        self.0
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .unchecked = false;
    }

    #[must_use]
    pub fn get(&self) -> Option<PathBuf> {
        self.current().program
    }

    pub(crate) fn current(&self) -> Choice {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[cfg(unix)]
pub(crate) fn can_run(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub(crate) fn can_run(file: &Path) -> bool {
    file.is_file()
}
