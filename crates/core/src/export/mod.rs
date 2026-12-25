//! Saving the kept rows of a result as a file.
//!
//! A window names a result and a format. The person names the file in a dialog of the host, so no
//! window can write anywhere else or anything else. Every row goes in as the query returned it:
//! what a window sorted, filtered or edited stays there.

mod formats;

use crate::{
    Service,
    audit::{AllowedBy, Audit, AuditKind, Outcome},
    query::rows_gone,
    results::ResultMeta,
    util::{broken_off, invalid, is_unsafe_char},
};
use formats::Rendered;
use mirno_contracts::{Actor, ErrorCode, ExportFormat, ResultId, SavedFile, ServiceError};
use std::{
    ffi::OsString,
    fs::File,
    io::{self, Write as _},
    path::Path,
    sync::Arc,
    time::Instant,
};

/// The name of a file whose tab has none that a file can have.
const UNNAMED: &str = "result";

/// A name for a file from the title of a tab, which an agent may have written. Only what every
/// system takes in a file name stays, so it can neither lead to another folder nor hide its ending.
fn file_name(title: &str, max_chars: usize, format: ExportFormat) -> String {
    let plain: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                ' '
            }
        })
        .collect();
    let words: Vec<&str> = plain.split_whitespace().collect();
    let name: String = words.join(" ").chars().take(max_chars).collect();
    let name = name.trim_end();
    let name = if name.is_empty() { UNNAMED } else { name };
    format!("{name}.{}", format.extension())
}

/// Writes the file beside its place and moves it there once it is whole. When that stops half way,
/// no part of it is left, and a file the person wanted to replace is as it was.
fn write_file(path: &Path, content: &[u8]) -> io::Result<()> {
    replace_file(path, |file| file.write_all(content))
}

fn replace_file(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    // Behind a link it is the file the link leads to that is replaced.
    let path = &std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let mut part = OsString::from(".");
    part.push(name);
    part.push(format!(".{}.part", uuid::Uuid::new_v4().simple()));
    let part = path.with_file_name(part);
    let mut file = File::create_new(&part)?;
    let written = write(&mut file).and_then(|()| {
        if let Ok(before) = std::fs::metadata(path) {
            file.set_permissions(before.permissions())?;
        }
        file.sync_all()
    });
    drop(file);
    let moved = written.and_then(|()| std::fs::rename(&part, path));
    if moved.is_err() {
        // The first failure is the one to report.
        let _ = std::fs::remove_file(&part);
    }
    moved
}

impl Service {
    /// `None` when the person closed the dialog.
    pub(crate) async fn save_result(
        self: &Arc<Self>,
        request_id: &str,
        result_id: &ResultId,
        format: ExportFormat,
    ) -> Result<Option<SavedFile>, ServiceError> {
        let meta = self.finished_result(result_id).await?;
        if !self.results.is_available(result_id) {
            return Err(rows_gone());
        }
        let _alone = self.no_open_dialog()?;
        let name = file_name(
            &self.title_of(&meta).await?,
            self.limits.export_name_max_chars,
            format,
        );
        let Some(path) = self.setup.config.files.choose_save_path(&name).await? else {
            return Ok(None);
        };
        // The dialog may have been open for a while.
        self.ensure_open()?;
        let started = Instant::now();
        let meta = self.finished_result(result_id).await?;
        let pages = self.results.pages(result_id).ok_or_else(rows_gone)?;
        let saved_as = path
            .file_name()
            .ok_or_else(|| invalid("That is not a name for a file."))?
            .to_string_lossy()
            .into_owned();
        let columns = meta.columns.clone();
        let (
            Rendered {
                rows, not_whole, ..
            },
            written,
        ) = tokio::task::spawn_blocking(move || {
            let rendered = formats::render(format, &columns, &pages);
            let written = write_file(&path, &rendered.content);
            (rendered, written)
        })
        .await
        .map_err(|error| broken_off("export", &error))?;
        written.map_err(|error| not_written(&error))?;
        let truncated = meta
            .summary
            .is_some_and(|summary| summary.truncated.is_some());
        let rt = self.runtime(&meta.target.connection_id).ok();
        self.record(Audit {
            kind: AuditKind::Export,
            actor: &Actor::Person,
            rt: rt.as_deref(),
            request_id,
            allowed_by: AllowedBy::Person,
            elapsed: started.elapsed(),
            rows: Some(rows),
            outcome: Outcome::Finished { truncated },
        })
        .await;
        Ok(Some(SavedFile {
            name: saved_as,
            rows,
            not_whole,
        }))
    }

    /// The rows of a query that was stopped or failed are a part of nobody knows what.
    async fn finished_result(
        self: &Arc<Self>,
        result_id: &ResultId,
    ) -> Result<ResultMeta, ServiceError> {
        let meta = self.authorize_result(&Actor::Person, result_id).await?;
        if meta.summary.is_none() {
            return Err(invalid(
                "This query has not finished, so its rows cannot be saved as a file.",
            ));
        }
        Ok(meta)
    }

    async fn title_of(&self, meta: &ResultMeta) -> Result<String, ServiceError> {
        match &meta.artifact {
            Some((artifact, _)) => Ok(self.load_artifact(artifact).await?.title),
            None => Ok(String::new()),
        }
    }
}

/// The path is the person's own, but a message about it can end in a log or a picture.
fn not_written(error: &io::Error) -> ServiceError {
    tracing::warn!(kind = ?error.kind(), "a result could not be saved as a file");
    let message = match error.kind() {
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
            "Mirno may not write there. Choose another folder."
        }
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
            "There is no space left for this file. Nothing was saved."
        }
        _ => "The file could not be written. Nothing was saved.",
    };
    ServiceError::new(ErrorCode::InvalidRequest, message)
}

/// Whether a spreadsheet would read the text as a formula. Some skip blank and invisible
/// characters first, and some accept the full-width forms, so both count. The grid has the same
/// rule for what it copies, and `tests/shared/skipped-characters.json` ties the two.
fn starts_like_formula(text: &str) -> bool {
    text.starts_with(['\t', '\r', '\n']) || starts_with_sign(text, |_| false)
}

/// Whether the first character that counts is one that starts a formula. `skipped` names others
/// that do not count.
fn starts_with_sign(text: &str, skipped: impl Fn(char) -> bool) -> bool {
    text.chars()
        .find(|c| !c.is_whitespace() && !is_unsafe_char(*c) && !skipped(*c))
        .is_some_and(|c| {
            matches!(
                c,
                '=' | '+' | '-' | '@' | '\u{FF1D}' | '\u{FF0B}' | '\u{FF0D}' | '\u{FF20}'
            )
        })
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests")]
mod tests {
    use super::*;

    #[test]
    fn a_title_becomes_a_name_that_leads_nowhere_else() {
        let name = |title| file_name(title, 20, ExportFormat::Csv);
        assert_eq!(name("Weekly signups"), "Weekly signups.csv");
        assert_eq!(name("../../etc/passwd"), "etc passwd.csv");
        assert_eq!(name("SELECT * FROM \"a\\b\""), "SELECT FROM a b.csv");
        assert_eq!(name("Zahlen für März"), "Zahlen für März.csv");
        assert_eq!(name("rows\u{202E}vsc.exe"), "rows vsc exe.csv");
        assert_eq!(
            name("a very long title that goes on"),
            "a very long title th.csv"
        );
        for nothing in ["", " ", "...", "\u{200B}"] {
            assert_eq!(name(nothing), "result.csv");
        }
        assert_eq!(file_name("a", 20, ExportFormat::Json), "a.json");
    }

    #[test]
    fn a_file_that_cannot_be_written_leaves_what_is_there() {
        let dir = tempfile::tempdir().expect("a folder");
        let folder = dir.path().join("folder");
        std::fs::create_dir(&folder).expect("a folder");
        assert!(write_file(&folder, b"x").is_err());
        assert!(folder.is_dir());
        let file = dir.path().join("a.csv");
        write_file(&file, b"a longer text").expect("written");
        write_file(&file, b"short").expect("written");
        assert_eq!(std::fs::read(&file).expect("the file"), b"short");
    }

    #[test]
    fn a_disk_that_fills_up_keeps_the_file_that_was_to_be_replaced() {
        let dir = tempfile::tempdir().expect("a folder");
        let file = dir.path().join("a.csv");
        write_file(&file, b"before").expect("written");
        let full = replace_file(&file, |part| {
            part.write_all(b"half")?;
            Err(io::ErrorKind::StorageFull.into())
        });
        assert_eq!(full.expect_err("full").kind(), io::ErrorKind::StorageFull);
        assert_eq!(std::fs::read(&file).expect("the file"), b"before");
        assert_eq!(dir.path().read_dir().expect("a folder").count(), 1);
    }

    #[test]
    fn the_grid_skips_the_same_characters_before_a_formula() {
        let kept = include_str!("../../../../tests/shared/skipped-characters.json");
        let kept: Vec<(u32, u32)> = serde_json::from_str(kept).expect("ranges");
        for c in '\0'..=char::MAX {
            let listed = kept
                .iter()
                .any(|&(first, last)| (first..=last).contains(&u32::from(c)));
            let skipped = starts_with_sign(&format!("{c}="), |_| false)
                && !starts_with_sign(&format!("{c}x"), |_| false);
            assert_eq!(skipped, listed, "{c:?}");
        }
    }
}
