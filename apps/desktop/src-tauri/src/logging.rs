//! What Mirno writes about its own work: to the terminal it was started from, and to a file a
//! person can look at and share.
//!
//! The file only takes lines of Mirno's own code, whatever `MIRNO_LOG` says. Libraries write
//! statements and values at their detailed levels, and those must not end in a shared file.

use mirno_contracts::defaults;
use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, PoisonError},
};
use tracing_subscriber::{EnvFilter, Layer, layer::SubscriberExt, util::SubscriberInitExt};

/// Variable that overrides what the terminal gets. The default shows warnings from dependencies
/// and information from Mirno. Row values, SQL text and credentials are never logged at those
/// levels.
const FILTER_VARIABLE: &str = "MIRNO_LOG";
const DEFAULT_FILTER: &str = "warn,mirno_desktop=info,mirno_core=info";
const FILE_FILTER: &str = "off,mirno_desktop=info,mirno_core=info,mirno_agents=warn,\
    mirno_link=warn,mirno_store=warn,mirno_drivers=warn";

static FILE: OnceLock<LogFile> = OnceLock::new();

pub fn init() {
    let terminal =
        EnvFilter::try_from_env(FILTER_VARIABLE).unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));
    // A second initialisation (tests) is harmless.
    let _ = tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(io::stderr)
                .with_filter(terminal),
        )
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(|| ToFile)
                .with_filter(EnvFilter::new(FILE_FILTER)),
        )
        .try_init();
    log_panics();
}

/// From here on lines also go to the file. Without a folder to write in, Mirno works without one.
pub fn keep_in(folder: &Path) {
    let help = &defaults().help;
    match LogFile::open(folder, &help.log_file, help.log_max_bytes) {
        Ok(file) => {
            let _ = FILE.set(file);
        }
        Err(error) => tracing::warn!(kind = ?error.kind(), "no log file can be kept"),
    }
}

/// `None` when no file is kept.
pub fn file() -> Option<&'static LogFile> {
    FILE.get()
}

/// Where a panic happened. What it says goes to the terminal only, because it can quote what the
/// code worked on.
fn log_panics() {
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let place = info.location().map(ToString::to_string);
        tracing::error!(target: "mirno_desktop", place, "something in Mirno panicked");
        print(info);
    }));
}

/// The formatter hands over one whole line at a time.
struct ToFile;

impl Write for ToFile {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        if let Some(file) = file() {
            file.append(line)?;
        }
        Ok(line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A file that starts anew when it is full, and keeps the one before.
pub struct LogFile {
    path: PathBuf,
    max_bytes: u64,
    open: Mutex<File>,
}

impl LogFile {
    fn open(folder: &Path, name: &str, max_bytes: u64) -> io::Result<Self> {
        let mut builder = DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(folder)?;
        let path = folder.join(name);
        Ok(Self {
            open: Mutex::new(append_to(&path)?),
            path,
            max_bytes,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn earlier(&self) -> PathBuf {
        self.path.with_extension("old.log")
    }

    fn append(&self, line: &[u8]) -> io::Result<()> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let size = open.metadata()?.len();
        if size > 0 && size + line.len() as u64 > self.max_bytes {
            fs::rename(&self.path, self.earlier())?;
            *open = append_to(&self.path)?;
        }
        open.write_all(line)
    }

    /// The last lines, oldest first. The folder of the person is written as `~`.
    pub fn last_lines(&self, most: usize, home: Option<&Path>) -> Vec<String> {
        let mut text = String::new();
        for path in [&self.earlier(), &self.path] {
            let bytes = fs::read(path).unwrap_or_default();
            text.push_str(&String::from_utf8_lossy(&bytes));
        }
        if let Some(home) = home.and_then(Path::to_str).filter(|home| home.len() > 1) {
            text = text.replace(home, "~");
        }
        let lines: Vec<&str> = text.lines().collect();
        lines[lines.len().saturating_sub(most)..]
            .iter()
            .map(|line| (*line).to_owned())
            .collect()
    }
}

fn append_to(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_file_starts_anew_and_the_last_lines_come_from_both() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("logs");
        let log = LogFile::open(&folder, "mirno.log", 20).unwrap();
        for line in [
            "one 45678\n",
            "two 45678\n",
            "three 678\n",
            "four 5678\n",
            "five\n",
        ] {
            log.append(line.as_bytes()).unwrap();
        }
        assert_eq!(log.last_lines(2, None), ["four 5678", "five"]);
        assert_eq!(log.last_lines(9, None), ["three 678", "four 5678", "five"]);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
        // Opened again, it goes on where it was.
        let again = LogFile::open(&folder, "mirno.log", 20).unwrap();
        again.append(b"six\n").unwrap();
        assert_eq!(again.last_lines(2, None), ["five", "six"]);
    }

    #[test]
    fn the_folder_of_the_person_is_not_named() {
        let dir = tempfile::tempdir().unwrap();
        let log = LogFile::open(dir.path(), "mirno.log", 1000).unwrap();
        log.append(b"no file at /home/person/data/x\n").unwrap();
        let lines = log.last_lines(1, Some(Path::new("/home/person")));
        assert_eq!(lines, ["no file at ~/data/x"]);
    }

    #[cfg(unix)]
    #[test]
    fn only_the_person_can_read_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("logs");
        let log = LogFile::open(&folder, "mirno.log", 1000).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&folder), mode(log.path())), (0o700, 0o600));
    }

    #[test]
    fn the_file_takes_nothing_of_the_libraries_and_no_text_of_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        init();
        keep_in(dir.path());
        tracing::error!(target: "tokio_postgres", "SENTINEL-LIBRARY");
        tracing::debug!(target: "mirno_core", "SENTINEL-DETAIL");
        tracing::info!(target: "mirno_core", "service started");
        let _ = std::thread::spawn(|| panic!("SENTINEL-VALUE")).join();
        let text = file().unwrap().last_lines(100, None).join("\n");
        assert!(text.contains("service started"), "{text}");
        assert!(text.contains("logging.rs"), "{text}");
        assert!(!text.contains("SENTINEL"), "{text}");
    }
}
