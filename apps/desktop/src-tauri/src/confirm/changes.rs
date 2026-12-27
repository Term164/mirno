//! The words of the dialogs that write to a database, settle an outcome or delete a way back.
//!
//! Names and values come from a database or an agent. Each one is put on one line, so it cannot
//! add a line that looks like Mirno wrote it.

use mirno_contracts::{Cell, ChangeAction, Environment, NamedCell, RowChange};
use mirno_core::{ChangePrompt, ForgetPrompt, ReviewedIn, SettlePrompt};

use super::{environment_label, limits, name, object};
use crate::{MAIN_WINDOW, REVIEW_WINDOW, sanitize::escaped};

pub(super) const FORGET_TITLE: &str = "Delete old values?";
pub(super) const FORGET_LABEL: &str = "Delete";

/// "1 update" and "3 updates".
fn count(number: usize, one: &str, many: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { many })
}

fn rows(number: u32) -> String {
    format!("{number} {}", if number == 1 { "row" } else { "rows" })
}

/// The one window the dialog may open over.
pub(super) fn window_of(prompt: &ChangePrompt) -> &'static [&'static str] {
    match prompt.reviewed_in {
        ReviewedIn::ReviewWindow => &[REVIEW_WINDOW],
        ReviewedIn::MainWindow => &[MAIN_WINDOW],
    }
}

pub(super) fn change_title(prompt: &ChangePrompt) -> String {
    let what = count(prompt.rows.len(), "row", "rows");
    let place = place(prompt);
    if prompt.is_revert {
        format!("Revert {what} in {place}?")
    } else {
        let verb = match prompt.action {
            ChangeAction::Update => "Update",
            ChangeAction::Insert => "Add",
            ChangeAction::Delete => "Delete",
        };
        format!("{verb} {what} in {place}?")
    }
}

/// The environment, or the name of the connection when nobody has said which environment it is.
fn place(prompt: &ChangePrompt) -> String {
    match prompt.environment {
        Environment::Unclassified => name(&prompt.connection_name),
        known => known.label().to_owned(),
    }
}

/// The database and the table in it. On MySQL the schema is the database, so it is named once.
fn table(prompt: &ChangePrompt) -> String {
    let table = object(&format!("{}.{}", prompt.table.schema, prompt.table.name));
    if prompt.table.schema == prompt.database {
        table
    } else {
        format!("{}, {table}", name(&prompt.database))
    }
}

pub(super) fn approve_label(prompt: &ChangePrompt) -> String {
    let (one, many) = match prompt.action {
        ChangeAction::Update => ("update", "updates"),
        ChangeAction::Insert => ("new row", "new rows"),
        ChangeAction::Delete => ("deletion", "deletions"),
    };
    format!("Approve {} once", count(prompt.rows.len(), one, many))
}

/// What a value says, and the mark around it. Text stands in quotation marks, so the text NULL
/// and no value look different.
fn content(cell: &Cell) -> (String, [&'static str; 2]) {
    const BARE: [&str; 2] = ["", ""];
    match cell {
        Cell::Null => ("NULL".to_owned(), BARE),
        Cell::Bool { v } => (v.to_string(), BARE),
        Cell::Text { v, .. } if v.is_empty() => ("empty text".to_owned(), BARE),
        Cell::Text { v, .. } => (escaped(v), ["\u{201C}", "\u{201D}"]),
        Cell::Int { v }
        | Cell::Decimal { v }
        | Cell::Float { v }
        | Cell::Json { v }
        | Cell::Date { v }
        | Cell::Time { v }
        | Cell::Timestamp { v, .. }
        | Cell::Uuid { v } => (escaped(v), BARE),
        Cell::Bytes { size } => (format!("{size} bytes"), BARE),
        Cell::Unsupported { type_name } => {
            (format!("a value of type {}", escaped(type_name)), BARE)
        }
    }
}

/// At most the allowed number of characters of a value, beginning at `from`. Says how long the
/// whole value is when that is not all of it.
fn excerpt(cell: &Cell, from: usize) -> String {
    let (text, [open, close]) = content(cell);
    let most = limits().value_max_chars;
    let length = text.chars().count();
    let shown: String = text.chars().skip(from).take(most).collect();
    let before = if from > 0 { "\u{2026}" } else { "" };
    if from == 0 && length <= most {
        return format!("{open}{shown}{close}");
    }
    let after = if from + most < length { "\u{2026}" } else { "" };
    format!("{open}{before}{shown}{after}{close} ({length} characters)")
}

fn value(cell: &Cell) -> String {
    excerpt(cell, 0)
}

/// Both values of a column. Long ones that begin the same are shown from where they differ, so a
/// change is always visible.
fn values(before: &Cell, after: &Cell) -> [String; 2] {
    let most = limits().value_max_chars;
    let (old, new) = (content(before).0, content(after).0);
    let same = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .count();
    let from = if same < most { 0 } else { same - most / 4 };
    [before, after].map(|cell| excerpt(cell, from))
}

fn named(cells: &[NamedCell]) -> String {
    let parts: Vec<String> = cells
        .iter()
        .map(|cell| format!("{} {}", object(&cell.column), value(&cell.value)))
        .collect();
    parts.join(", ")
}

/// The key of a row and what happens to it. A row that is added has no old values and one that is
/// deleted has no new ones, so the other ones are listed.
fn row_line(action: ChangeAction, row: &RowChange) -> String {
    let listed = match action {
        ChangeAction::Update => return updated_line(row),
        ChangeAction::Insert => &row.after,
        ChangeAction::Delete => &row.before,
    };
    // The database gives the key of a row that comes without one.
    let mut parts = vec![named(&row.key), named(listed)];
    parts.retain(|part| !part.is_empty());
    parts.join(" \u{2014} ")
}

fn updated_line(row: &RowChange) -> String {
    let changes: Vec<String> = row
        .before
        .iter()
        .zip(&row.after)
        .map(|(before, after)| {
            let [old, new] = values(&before.value, &after.value);
            format!("{}: {old} \u{2192} {new}", object(&before.column))
        })
        .collect();
    format!("{} \u{2014} {}", named(&row.key), changes.join("; "))
}

pub(super) fn render_change(prompt: &ChangePrompt) -> String {
    let shown = limits().changed_rows_shown;
    let mut lines: Vec<String> = prompt
        .rows
        .iter()
        .take(shown)
        .map(|row| row_line(prompt.action, row))
        .collect();
    let more = prompt.rows.len().saturating_sub(shown);
    if more > 0 {
        let more = count(more, "more row", "more rows");
        let place = match prompt.reviewed_in {
            ReviewedIn::ReviewWindow => "the review window",
            ReviewedIn::MainWindow => "the tab of the change",
        };
        lines.push(format!("and {more}, listed in {place}"));
    }
    if !prompt.filled_in.is_empty() {
        let columns: Vec<String> = prompt.filled_in.iter().map(|name| object(name)).collect();
        lines.push(format!("The database fills in {}.", columns.join(", ")));
    }
    if !prompt.warnings.is_empty() {
        lines.push(String::new());
        lines.extend(prompt.warnings.iter().map(|text| escaped(text)));
    }
    format!(
        "Project: {project}\n\
         Connection: {connection}\n\
         Environment: {environment}\n\
         Endpoint: {endpoint}\n\
         Table: {table}\n\n\
         {rows}\n\n\
         Revert is available for {days} if these rows remain unchanged. No changes have been made.",
        project = name(&prompt.project_name),
        connection = name(&prompt.connection_name),
        environment = environment_label(prompt.environment),
        endpoint = name(&prompt.endpoint_label),
        table = table(prompt),
        rows = lines.join("\n"),
        days = count(prompt.retention_days as usize, "day", "days"),
    )
}

pub(super) fn settle_title(prompt: &SettlePrompt) -> &'static str {
    if prompt.saved {
        "Mark as saved?"
    } else {
        "Mark as not saved?"
    }
}

pub(super) fn settle_label(prompt: &SettlePrompt) -> &'static str {
    if prompt.saved {
        "Mark as saved"
    } else {
        "Mark as not saved"
    }
}

pub(super) fn render_settlement(prompt: &SettlePrompt) -> String {
    let found = prompt.evidence.as_ref().map_or_else(
        || "Mirno has not checked the rows.".to_owned(),
        |found| {
            let [new, old, other] = [found.new_values, found.old_values, found.other].map(rows);
            match prompt.action {
                ChangeAction::Update => format!(
                    "At the last check {new} held the new values, {old} the old values, and \
                     {other} neither."
                ),
                ChangeAction::Insert => format!(
                    "At the last check {new} stood in the table as added, {old} did not exist, \
                     and {other} had other values."
                ),
                ChangeAction::Delete => format!(
                    "At the last check {new} no longer existed, {old} stood in the table as \
                     before, and {other} had other values."
                ),
            }
        },
    );
    let others = match prompt.action {
        ChangeAction::Update => "written the same values",
        ChangeAction::Insert => "added the same rows",
        ChangeAction::Delete => "deleted the same rows",
    };
    let then = if prompt.saved {
        "The receipt will say that the change was saved, and you can ask for a revert."
    } else {
        "The receipt will say that the change was not saved. The old values are deleted."
    };
    format!(
        "{target}\n\n\
         The connection closed during commit, so Mirno does not know the outcome. {found} Someone \
         else could have {others}.\n\n\
         {then} This does not change the database.",
        target = target(
            &prompt.project_name,
            &prompt.connection_name,
            &environment_label(prompt.environment),
            &prompt.title,
            prompt.rows
        ),
    )
}

pub(super) fn render_forgetting(prompt: &ForgetPrompt) -> String {
    let then = if prompt.outcome_unknown {
        "The outcome of this change is unknown. Without these values Mirno cannot check it."
    } else {
        "Mirno cannot revert this change afterwards."
    };
    format!(
        "{target}\n\n\
         Mirno deletes the old and new values it keeps for this change. {then} The receipt stays.",
        target = target(
            &prompt.project_name,
            &prompt.connection_name,
            &environment_label(prompt.environment),
            &prompt.title,
            prompt.rows
        ),
    )
}

fn target(project: &str, connection: &str, environment: &str, title: &str, changed: u32) -> String {
    format!(
        "Project: {}\nConnection: {}\nEnvironment: {environment}\nChange: {}, {}",
        name(project),
        name(connection),
        name(title),
        rows(changed)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirno_contracts::{OutcomeEvidence, TableRef, defaults};

    fn cell(column: &str, value: Cell) -> NamedCell {
        NamedCell {
            column: column.into(),
            value,
        }
    }

    /// Rows that are added or deleted, each with a status.
    fn rows_of(action: ChangeAction, ids: impl Iterator<Item = i64>) -> ChangePrompt {
        let mut prompt = ChangePrompt {
            action,
            environment: Environment::Local,
            ..change(ids, "inactive")
        };
        for row in &mut prompt.rows {
            match action {
                ChangeAction::Update => {}
                ChangeAction::Insert => row.before.clear(),
                ChangeAction::Delete => row.after.clear(),
            }
        }
        prompt
    }

    fn change(ids: impl Iterator<Item = i64>, new: &str) -> ChangePrompt {
        ChangePrompt {
            reviewed_in: ReviewedIn::ReviewWindow,
            project_name: "Lumen".into(),
            connection_name: "Main".into(),
            environment: Environment::Production,
            endpoint_label: "lumen.sqlite".into(),
            database: "lumen".into(),
            table: TableRef {
                schema: "main".into(),
                name: "accounts".into(),
            },
            action: ChangeAction::Update,
            rows: ids
                .map(|id| RowChange {
                    key: vec![cell("id", Cell::int(id))],
                    before: vec![cell("status", Cell::text("active"))],
                    after: vec![cell("status", Cell::text(new))],
                    also_changed: Vec::new(),
                })
                .collect(),
            warnings: Vec::new(),
            filled_in: Vec::new(),
            retention_days: 7,
            is_revert: false,
        }
    }

    #[test]
    fn the_approval_names_the_target_the_count_and_every_value() {
        let prompt = change([104, 118, 203].into_iter(), "inactive");
        assert_eq!(change_title(&prompt), "Update 3 rows in Production?");
        assert_eq!(approve_label(&prompt), "Approve 3 updates once");
        let text = render_change(&prompt);
        assert!(text.contains("Table: lumen, main.accounts"));
        for id in [104, 118, 203] {
            let line = format!(
                "id {id} \u{2014} status: \u{201C}active\u{201D} \u{2192} \u{201C}inactive\u{201D}"
            );
            assert!(text.lines().any(|l| l == line), "{text}");
        }
        assert!(text.contains("Revert is available for 7 days"));
        let one = ChangePrompt {
            is_revert: true,
            ..change([1].into_iter(), "x")
        };
        assert_eq!(change_title(&one), "Revert 1 row in Production?");
        assert_eq!(approve_label(&one), "Approve 1 update once");
    }

    #[test]
    fn rows_that_are_added_or_deleted_are_listed_with_their_values() {
        let deleted = rows_of(ChangeAction::Delete, [104, 118].into_iter());
        assert_eq!(change_title(&deleted), "Delete 2 rows in Local?");
        assert_eq!(approve_label(&deleted), "Approve 2 deletions once");
        let line = "id 118 \u{2014} status \u{201C}active\u{201D}";
        assert!(render_change(&deleted).lines().any(|l| l == line));

        let mut added = rows_of(ChangeAction::Insert, [7].into_iter());
        assert_eq!(change_title(&added), "Add 1 row in Local?");
        assert_eq!(approve_label(&added), "Approve 1 new row once");
        let line = "id 7 \u{2014} status \u{201C}inactive\u{201D}";
        assert!(render_change(&added).lines().any(|l| l == line));
        added.rows[0].key.clear();
        added.filled_in = vec!["id".into(), "made\nEnvironment: Production".into()];
        let text = render_change(&added);
        assert!(text.lines().any(|l| l == "status \u{201C}inactive\u{201D}"));
        assert!(text.contains("\nThe database fills in id, made"), "{text}");
        let environments = text.lines().filter(|l| l.starts_with("Environment:"));
        assert_eq!(environments.count(), 1);
    }

    #[test]
    fn a_connection_of_unknown_environment_is_named() {
        let prompt = ChangePrompt {
            environment: Environment::Unclassified,
            ..change([1].into_iter(), "x")
        };
        assert_eq!(change_title(&prompt), "Update 1 row in Main?");
        let text = render_change(&prompt);
        assert!(text.contains("Environment: Unknown, handled like production"));
    }

    #[test]
    fn a_schema_that_is_the_database_is_named_once() {
        let prompt = ChangePrompt {
            database: "main".into(),
            ..change([1].into_iter(), "x")
        };
        assert!(render_change(&prompt).contains("\nTable: main.accounts\n"));
    }

    #[test]
    fn rows_that_do_not_fit_are_counted() {
        let shown = defaults().limits.dialogs.changed_rows_shown;
        let total = i64::try_from(shown).unwrap() + 4;
        let prompt = change(0..total, "x");
        let text = render_change(&prompt);
        assert_eq!(text.lines().filter(|l| l.starts_with("id ")).count(), shown);
        assert!(text.contains("and 4 more rows, listed in the review window"));
        let in_tab = ChangePrompt {
            reviewed_in: ReviewedIn::MainWindow,
            ..prompt
        };
        assert!(render_change(&in_tab).contains("rows, listed in the tab of the change"));
    }

    #[test]
    fn the_dialog_belongs_to_the_window_that_shows_the_change() {
        let prompt = change([1].into_iter(), "x");
        assert_eq!(window_of(&prompt), [REVIEW_WINDOW]);
        let in_tab = ChangePrompt {
            reviewed_in: ReviewedIn::MainWindow,
            ..prompt
        };
        assert_eq!(window_of(&in_tab), [MAIN_WINDOW]);
    }

    #[test]
    fn a_warning_has_a_line_of_its_own() {
        let warning = "The change has no condition, so it is for every row of the table.";
        let prompt = ChangePrompt {
            warnings: vec![warning.into()],
            ..change([1].into_iter(), "x")
        };
        assert!(render_change(&prompt).lines().any(|line| line == warning));
    }

    #[test]
    fn a_value_cannot_add_a_line_or_pass_for_no_value() {
        let text = render_change(&change(
            [1].into_iter(),
            "x\u{202E}\nEnvironment: Local\r\nNo changes",
        ));
        assert_eq!(
            text.lines()
                .filter(|l| l.starts_with("Environment:"))
                .count(),
            1
        );
        assert!(!text.contains('\u{202E}'));
        assert_eq!(value(&Cell::Null), "NULL");
        assert_eq!(value(&Cell::text("NULL")), "\u{201C}NULL\u{201D}");
        assert_eq!(value(&Cell::text("")), "empty text");
        let long = value(&Cell::text("a".repeat(5000)));
        assert!(
            long.ends_with("a\u{2026}\u{201D} (5000 characters)"),
            "{long}"
        );
        assert!(long.chars().count() < defaults().limits.dialogs.value_max_chars + 30);
    }

    #[test]
    fn a_change_is_visible_also_when_it_is_hidden_or_far_in() {
        let long = "a".repeat(400);
        for (old, new) in [
            ("bob".to_owned(), "bob ".to_owned()),
            ("bob".to_owned(), "bob\u{200B}".to_owned()),
            ("a b".to_owned(), "a\u{A0}b".to_owned()),
            (format!("{long}x"), format!("{long}y")),
            (format!("{long}x{long}"), format!("{long}y{long}")),
            (long.clone(), format!("{long}b")),
        ] {
            let [before, after] = values(&Cell::text(old), &Cell::text(new));
            let shown = |text: &str| text.split(" (").next().unwrap().to_owned();
            assert_ne!(shown(&before), shown(&after));
        }
    }

    #[test]
    fn settling_says_what_was_found_and_that_the_database_stays_as_it_is() {
        let prompt = |action, saved, evidence| SettlePrompt {
            action,
            project_name: "Lumen\nEnvironment: Local".into(),
            connection_name: "Main".into(),
            environment: Environment::Production,
            title: "Disable the test accounts".into(),
            rows: 3,
            saved,
            evidence,
        };
        let found = OutcomeEvidence {
            checked_at: "2026-01-01T00:00:00Z".into(),
            new_values: 3,
            old_values: 0,
            other: 0,
        };
        let text = render_settlement(&prompt(ChangeAction::Update, true, Some(found.clone())));
        assert!(text.contains("3 rows held the new values, 0 rows the old values, and 0 rows"));
        assert!(text.contains("This does not change the database."));
        let text = render_settlement(&prompt(ChangeAction::Delete, true, Some(found.clone())));
        assert!(text.contains("3 rows no longer existed, 0 rows stood in the table as before"));
        let text = render_settlement(&prompt(ChangeAction::Insert, true, Some(found)));
        assert!(text.contains("3 rows stood in the table as added, 0 rows did not exist"));
        let text = render_settlement(&prompt(ChangeAction::Update, false, None));
        assert!(text.contains("Mirno has not checked the rows."));
        assert_eq!(
            text.lines()
                .filter(|l| l.starts_with("Environment:"))
                .count(),
            1
        );
    }
}
