//! Finding a program a person installed. An app started from the Dock or a menu does not get the
//! search path of a terminal, so the usual install folders are looked through as well.

use crate::platform::{can_run, command_line};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

/// `~/x` in the home folder of this user. `None` when the folder is not known.
fn expand(folder: &str, home: Option<&Path>) -> Option<PathBuf> {
    match folder.strip_prefix("~/") {
        // Joined part by part, so that the whole path is written the way of the system.
        Some(rest) => Some(
            rest.split('/')
                .fold(home?.to_path_buf(), |f, part| f.join(part)),
        ),
        None => Some(PathBuf::from(folder)),
    }
}

/// The folders to look in, in order and without repeats: the search path first, then `usual`.
/// Relative entries are left out, because they would depend on where Mirno was started. On Windows
/// `/usr/bin` is one of them: it names no drive, and anyone could make such a folder.
pub(super) fn folders(usual: &[String]) -> Vec<PathBuf> {
    let home = std::env::home_dir();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut found: Vec<PathBuf> = Vec::new();
    let usual = usual.iter().filter_map(|f| expand(f, home.as_deref()));
    for folder in std::env::split_paths(&path).chain(usual) {
        if folder.is_absolute() && !found.contains(&folder) {
            found.push(folder);
        }
    }
    found
}

pub(super) fn find(name: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    folders.iter().map(|f| f.join(&file)).find(|f| can_run(f))
}

/// The search path for a program at `program`. Its own folder comes first, because one that was
/// installed with Node needs the Node beside it.
pub(super) fn search_path(program: &Path, folders: &[PathBuf]) -> OsString {
    let own = program.parent().map(Path::to_path_buf);
    std::env::join_paths(own.iter().chain(folders)).unwrap_or_default()
}

/// A line that starts the program in the shell of a person.
pub(super) fn command(program: &Path, arguments: &[String], home: Option<&Path>) -> String {
    std::iter::once(command_line(program, home))
        .chain(arguments.iter().cloned())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `2.1.356` from `2.1.356 (Claude Code)`.
pub(super) fn version_in(text: &str) -> Option<&str> {
    text.split_whitespace().find(|word| parts(word).is_some())
}

fn parts(version: &str) -> Option<[u64; 3]> {
    let core = version.split(['-', '+']).next()?;
    let mut numbers = core.split('.').map(|n| n.parse::<u64>().ok());
    let found = [numbers.next()??, numbers.next()??, numbers.next()??];
    numbers.next().is_none().then_some(found)
}

/// Whether `version` is `least` or later. Something that is not a version never is.
pub(super) fn at_least(version: &str, least: &str) -> bool {
    matches!((parts(version), parts(least)), (Some(v), Some(l)) if v >= l)
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_and_compared_as_numbers() {
        assert_eq!(version_in("2.1.356 (Claude Code)\n"), Some("2.1.356"));
        assert_eq!(version_in("codex-cli 0.180.0"), Some("0.180.0"));
        assert_eq!(version_in("no version here 1.2"), None);
        assert!(at_least("2.1.356", "2.1.248"));
        assert!(at_least("2.10.0", "2.9.9"));
        assert!(at_least("3.0.0-beta.1", "2.1.248"));
        assert!(!at_least("2.1.247", "2.1.248"));
        assert!(!at_least("latest", "2.1.248"));
    }

    #[test]
    fn a_home_folder_is_filled_in_and_never_guessed() {
        let home = Path::new("/home/person");
        assert_eq!(
            expand("~/.local/bin", Some(home)).unwrap(),
            home.join(".local/bin")
        );
        assert_eq!(expand("~/.local/bin", None), None);
        assert_eq!(expand("/usr/bin", None).unwrap(), Path::new("/usr/bin"));
    }

    #[cfg(unix)]
    #[test]
    fn a_command_for_a_terminal_names_the_program_with_its_folder() {
        let line = |program: &str| {
            let home = Some(Path::new("/home/person"));
            command(Path::new(program), &["auth".into(), "login".into()], home)
        };
        assert_eq!(
            line("/home/person/.local/bin/claude"),
            "~/.local/bin/claude auth login"
        );
        assert_eq!(line("/usr/bin/claude"), "/usr/bin/claude auth login");
        assert_eq!(
            line("/home/person/My $(tools)/it's"),
            r"'/home/person/My $(tools)/it'\''s' auth login"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_command_for_a_terminal_names_the_program_with_its_folder() {
        let line = |program: &str| command(Path::new(program), &["login".into()], None);
        assert_eq!(
            line(r"C:\Users\person\.local\bin\claude.exe"),
            r"C:\Users\person\.local\bin\claude.exe login"
        );
        assert_eq!(
            line(r"C:\My $(tools)\it's\claude.exe"),
            r"& 'C:\My $(tools)\it''s\claude.exe' login"
        );
        assert_eq!(
            line("C:\\it\u{2019}s; calc\\claude.exe"),
            "& 'C:\\it\u{2019}\u{2019}s; calc\\claude.exe' login"
        );
    }

    /// Anyone on the computer could make such a folder and put a program into it.
    #[cfg(windows)]
    #[test]
    fn a_folder_without_a_drive_is_not_searched() {
        let usual = ["/usr/bin", "/bin", "~/bin"].map(str::to_owned);
        let found = folders(&usual);
        assert!(found.contains(&std::env::home_dir().unwrap().join("bin")));
        assert!(!found.contains(&PathBuf::from("/usr/bin")));
        assert!(!found.contains(&PathBuf::from("/bin")));
        assert!(found.iter().all(|folder| folder.is_absolute()));
    }

    /// A batch file reads its arguments in its own way.
    #[cfg(windows)]
    #[test]
    fn only_a_program_is_found() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["tool", "tool.cmd", "tool.exe", "other.cmd"] {
            std::fs::write(folder.path().join(name), "").unwrap();
        }
        let folders = [folder.path().to_path_buf()];
        assert_eq!(find("tool", &folders), Some(folder.path().join("tool.exe")));
        assert_eq!(find("other", &folders), None);
        assert!(!can_run(&folder.path().join("tool.cmd")));
        assert!(!can_run(&folder.path().join("gone.exe")));
    }

    #[cfg(unix)]
    #[test]
    fn only_a_file_that_can_run_is_found() {
        use std::os::unix::fs::PermissionsExt;
        let (plain, runs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let with_space = runs.path().join("My Programs");
        std::fs::create_dir(&with_space).unwrap();
        std::fs::write(plain.path().join("tool"), "").unwrap();
        let program = with_space.join("tool");
        std::fs::write(&program, "").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let folders = [plain.path().to_path_buf(), with_space];
        assert_eq!(find("tool", &folders), Some(program));
        assert_eq!(find("other", &folders), None);
    }
}
