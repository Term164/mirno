//! What the engines share when they put a change together, compare its rows and write it. The
//! engines behind a server compare rows by marks that the server makes, so the values of columns
//! that are not part of a change stay there, and they wait for a commit that may be answered late
//! or never.

use super::{
    ChangeSet, ChangedRow, ColumnMarks, CommitOutcome, NotApplied, Resolved, RowDigest, RowNow,
    RowPrint, RowState, StoredValue, WriteRights, hex,
};
use crate::{DriverError, messages::change as say};
use mirno_contracts::{Cell, ChangeAction, ErrorCode, TableRef};
use sha2::{Digest, Sha256};
use std::{future::Future, time::Duration};
use tokio::{sync::oneshot, time::timeout};

/// Why a table, a column or a value cannot take part. A sentence for people.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unfit(pub String);

impl From<Unfit> for Resolved {
    fn from(Unfit(reason): Unfit) -> Self {
        Self::refused(reason)
    }
}

/// What a set says about its table, before it has rows. The only place where a [`ChangeSet`] is
/// made, so a new field of it is filled in once.
pub(crate) struct Facts {
    pub action: ChangeAction,
    pub table: TableRef,
    pub key_columns: Vec<String>,
    pub changed_columns: Vec<String>,
    /// See [`ChangeSet::filled_in`].
    pub filled_in: Vec<String>,
    /// What the writer runs once for each row.
    pub sql: String,
    /// See [`ChangeSet::inverse_sql`].
    pub inverse_sql: Option<String>,
    pub definition: String,
    /// Empty when the digests stand for every column.
    pub compared_columns: Vec<String>,
}

impl Facts {
    /// The change for rows that differ, or the refusal when none does. `unchanged` rows match and
    /// hold the new values already.
    pub fn resolve(self, rows: Vec<ChangedRow>, unchanged: u32, notes: Vec<String>) -> Resolved {
        if rows.is_empty() {
            return Resolved::refused(say::NOTHING_NEW);
        }
        Resolved::Ready {
            set: Box::new(ChangeSet {
                action: self.action,
                filled_in: self.filled_in,
                inverse_sql: self.inverse_sql,
                table: self.table,
                key_columns: self.key_columns,
                changed_columns: self.changed_columns,
                rows,
                sql: self.sql,
                definition: self.definition,
                compared_columns: self.compared_columns,
                booleans: Vec::new(),
            }),
            unchanged,
            notes,
        }
    }

    /// Puts the change together from the rows that match and the rows as they are, as
    /// [`changed_rows`] does.
    pub fn settle(
        self,
        matched: Vec<Matched>,
        found: Vec<Option<Standing>>,
        at: &[usize],
        asked: usize,
        notes: Vec<String>,
    ) -> Resolved {
        match changed_rows(matched, found, at, asked) {
            Ok((rows, unchanged)) => self.resolve(rows, unchanged, notes),
            Err(unfit) => unfit.into(),
        }
    }
}

/// Collects what makes a table the one that was reviewed.
pub(crate) struct Definition(Sha256);

impl Definition {
    pub fn new(start: &[u8]) -> Self {
        let mut hash = Sha256::new();
        hash.update(start);
        Self(hash)
    }

    /// The length goes in as well, so two lists of texts never give the same bytes.
    pub fn add(&mut self, part: &str) {
        self.0.update((part.len() as u64).to_le_bytes());
        self.0.update(part.as_bytes());
    }

    pub fn finish(self) -> String {
        hex(&self.0.finalize())
    }
}

/// Stands for one value of a column: the SHA-256 of its text, or nothing for a missing value.
pub(crate) type Mark = Option<String>;

/// A mark for each compared column of one row, in their order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Marks(pub Vec<Mark>);

impl Marks {
    pub fn print(&self) -> RowPrint {
        print(self.0.iter())
    }

    /// What stands for this row with other values in some of its columns. `at` says where each of
    /// `new` stands among the marks.
    pub fn print_with(&self, at: &[usize], new: &[Mark]) -> RowPrint {
        print(replaced(&self.0, at, new))
    }
}

/// The values of a row, with `new` standing where `at` says: `new[index]` replaces the value at
/// position `at[index]`.
pub(crate) fn replaced<'a, T>(
    row: &'a [T],
    at: &'a [usize],
    new: &'a [T],
) -> impl Iterator<Item = &'a T> + Clone {
    row.iter().enumerate().map(move |(position, old)| {
        at.iter()
            .position(|&changed| changed == position)
            .and_then(|index| new.get(index))
            .unwrap_or(old)
    })
}

/// A missing value and a mark never give the same bytes, because every mark has the same length.
fn print<'a>(marks: impl Iterator<Item = &'a Mark>) -> RowPrint {
    let marks: Vec<&str> = marks.map(|mark| mark.as_deref().unwrap_or("-")).collect();
    let mut hash = Sha256::new();
    for mark in &marks {
        hash.update(mark);
        hash.update([b'\n']);
    }
    RowPrint {
        digest: RowDigest::finish(hash),
        columns: ColumnMarks::new(marks.into_iter()),
    }
}

/// Whether a row that was read stays as it is until the transaction ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowLock {
    Free,
    Held,
}

/// The key of a row that a change matches, with its new values as the columns would hold them.
pub(crate) struct Matched {
    pub key: Vec<StoredValue>,
    pub after: Vec<StoredValue>,
    pub marks: Vec<Mark>,
}

/// A matched row as it is now.
pub(crate) struct Standing {
    /// The changed columns, or why they cannot be shown or put back.
    pub before: Result<Vec<StoredValue>, Unfit>,
    pub marks: Marks,
}

/// A row that a change deletes, as it is now.
pub(crate) fn deleted_row(
    key: Vec<StoredValue>,
    before: Vec<StoredValue>,
    print: RowPrint,
) -> ChangedRow {
    ChangedRow {
        key,
        before,
        after: Vec::new(),
        digest_before: print.digest,
        digest_after: RowDigest::gone(),
        columns_before: print.columns,
        columns_after: ColumnMarks::default(),
    }
}

/// A row that a change adds. What it looks like is known once it was added.
pub(crate) fn new_row(key: Vec<StoredValue>, after: Vec<StoredValue>) -> ChangedRow {
    ChangedRow {
        key,
        before: Vec::new(),
        after,
        digest_before: RowDigest::gone(),
        digest_after: RowDigest::open(),
        columns_before: ColumnMarks::default(),
        columns_after: ColumnMarks::default(),
    }
}

/// The values of the columns `wanted` out of `values`, which stand for the columns `names`. A column
/// without one is NULL.
pub(crate) fn picked(
    wanted: &[String],
    names: &[String],
    values: &[StoredValue],
) -> Vec<StoredValue> {
    wanted
        .iter()
        .map(|name| {
            let at = names.iter().position(|other| other == name);
            at.and_then(|at| values.get(at))
                .cloned()
                .unwrap_or(StoredValue::Null)
        })
        .collect()
}

/// A row as the database holds it after it was added.
pub(crate) struct Added {
    pub key: Vec<StoredValue>,
    /// The columns besides the key.
    pub values: Vec<StoredValue>,
    pub print: RowPrint,
}

/// The set `reviewed` with its rows as they were `added`. `sql` adds such a row with every column.
///
/// # Errors
/// Fails when a value that was reviewed, or a whole row that was, is another one now.
pub(crate) fn as_added(
    reviewed: &ChangeSet,
    added: Vec<Added>,
    sql: String,
) -> Result<ChangeSet, DriverError> {
    let kept = |names: &[String], wanted: &[StoredValue], now: &[StoredValue]| {
        wanted.len() == now.len()
            && names
                .iter()
                .zip(wanted.iter().zip(now))
                .all(|(name, (wanted, now))| reviewed.filled_in.contains(name) || wanted == now)
    };
    if added.len() != reviewed.rows.len() {
        return Err(not_as_reviewed());
    }
    let mut set = reviewed.clone();
    for (row, now) in set.rows.iter_mut().zip(added) {
        let same = kept(&reviewed.key_columns, &row.key, &now.key)
            && kept(&reviewed.changed_columns, &row.after, &now.values)
            && (row.digest_after == RowDigest::open() || row.digest_after == now.print.digest);
        if !same {
            return Err(not_as_reviewed());
        }
        row.key = now.key;
        row.after = now.values;
        row.digest_after = now.print.digest;
        row.columns_after = now.print.columns;
    }
    set.filled_in = Vec::new();
    set.sql = sql;
    Ok(set)
}

/// Refuses a change of no row or of too many.
pub(crate) fn count_fits(rows: usize, rows_max: u32) -> Result<(), Unfit> {
    if rows == 0 {
        Err(Unfit(say::NOTHING_MATCHES.to_owned()))
    } else if rows > rows_max as usize {
        Err(Unfit(say::too_many_rows(rows_max)))
    } else {
        Ok(())
    }
}

/// The rows that a change alters, and how many hold its values already. No row at all is for the
/// caller to refuse.
///
/// `at` says where each changed column stands among the marks. The first `asked` of them are set by
/// the statement. The rest are set by the table along with them, and alone they are no change.
pub(crate) fn changed_rows(
    matched: Vec<Matched>,
    found: Vec<Option<Standing>>,
    at: &[usize],
    asked: usize,
) -> Result<(Vec<ChangedRow>, u32), Unfit> {
    let mut changed = Vec::with_capacity(matched.len());
    let mut unchanged = 0;
    for (new, row) in matched.into_iter().zip(found) {
        let Some(row) = row else {
            return Err(Unfit(say::KEY_NOT_ONE_ROW.to_owned()));
        };
        let before = row.marks.print();
        let own = at.iter().zip(&new.marks).take(asked);
        let (own_at, own_marks): (Vec<usize>, Vec<Mark>) =
            own.map(|(&at, mark)| (at, mark.clone())).unzip();
        if row.marks.print_with(&own_at, &own_marks) == before {
            unchanged += 1;
            continue;
        }
        let after = row.marks.print_with(at, &new.marks);
        changed.push(ChangedRow {
            digest_before: before.digest,
            digest_after: after.digest,
            columns_before: before.columns,
            columns_after: after.columns,
            before: row.before?,
            after: new.after,
            key: new.key,
        });
    }
    Ok((changed, unchanged))
}

/// How a row stands to a change, with its changed columns as cells. `None` for no row, which is what
/// a change that adds or deletes rows expects before or after it.
/// `compared` names the columns that stand in the print.
pub(crate) fn row_now(
    wanted: &ChangedRow,
    compared: &[String],
    found: Option<(RowPrint, Vec<Cell>)>,
) -> RowNow {
    let Some((RowPrint { digest, columns }, values)) = found else {
        let gone = RowDigest::gone();
        return RowNow {
            state: if wanted.digest_before == gone {
                RowState::Before
            } else if wanted.digest_after == gone {
                RowState::After
            } else {
                RowState::Other
            },
            values: None,
            changed: Vec::new(),
        };
    };
    RowNow {
        state: if digest == wanted.digest_before {
            RowState::Before
        } else if digest == wanted.digest_after {
            RowState::After
        } else {
            RowState::Other
        },
        values: Some(values),
        changed: wanted.columns_before.changed(&columns, compared),
    }
}

pub(crate) fn cannot_write(message: impl Into<String>) -> DriverError {
    DriverError::new(ErrorCode::DatabaseError, message)
}

pub(crate) fn ended_early() -> DriverError {
    DriverError::new(ErrorCode::Internal, say::ENDED_EARLY)
}

pub(crate) fn took_too_long() -> DriverError {
    DriverError::new(ErrorCode::TimedOut, say::TOOK_TOO_LONG)
}

/// The columns of a change are not among those that its digests stand for.
pub(crate) fn columns_not_told_apart() -> DriverError {
    DriverError::new(ErrorCode::Internal, say::COLUMNS_NOT_TOLD_APART)
}

/// A row that was written is not what the person saw.
pub(crate) fn not_as_reviewed() -> DriverError {
    cannot_write(say::NOT_AS_REVIEWED)
}

/// Why an account cannot be used for changes.
pub(crate) fn unfit_account(reason: &str, rights: WriteRights) -> DriverError {
    let needed = match rights {
        WriteRights::UpdateRows => "read and update rows",
        WriteRights::EveryRow => "read, add, update and delete rows",
    };
    DriverError::new(
        ErrorCode::CapabilityDisabled,
        format!("{reason} Changes need an account that can only {needed}."),
    )
}

pub(crate) fn wrong_database() -> DriverError {
    DriverError::new(
        ErrorCode::IdentityMismatch,
        "The account for changes reaches another database than the one that is read.",
    )
}

/// What was made from the statement of a set, once that statement is known to be the one the
/// table gives. Only [`Confirmed::of`] makes one, and only a `Confirmed` can be run.
///
/// The writers prepare or explain the stored statement first and compare it with the text built
/// again from the table afterwards, on purpose: the server takes the lock of the table when it
/// reads the statement, and the comparison is only worth something under that lock. Nothing runs
/// before the comparison. A statement that was changed after the review is not run at all.
pub(crate) struct Confirmed<T>(T);

impl<T> Confirmed<T> {
    /// `made` comes from the `stored` text of the set, and `built` is the text the table gives now.
    pub fn of(made: T, stored: &str, built: &str) -> Result<Self, NotApplied> {
        if stored == built {
            Ok(Self(made))
        } else {
            Err(NotApplied::TableChanged)
        }
    }

    pub fn get(&self) -> &T {
        &self.0
    }
}

/// A commit that was asked for, until it is answered.
#[derive(Default)]
pub(crate) struct Commit(Option<oneshot::Receiver<CommitOutcome>>);

impl Commit {
    /// Runs `work`, which asks the server to commit, and waits `wait` for its answer. The work goes
    /// on for up to `longest` apart from this call, so the connection it owns stays open when the
    /// answer is late.
    pub async fn ask(
        &mut self,
        work: impl Future<Output = CommitOutcome> + Send + 'static,
        wait: Duration,
        longest: Duration,
    ) -> CommitOutcome {
        let (reply, answer) = oneshot::channel();
        tokio::spawn(async move {
            let outcome = timeout(longest, work).await;
            let _ = reply.send(outcome.unwrap_or(CommitOutcome::Unknown));
        });
        match timeout(wait, self.0.insert(answer)).await {
            Ok(answered) => answered.unwrap_or(CommitOutcome::Unknown),
            Err(_) => CommitOutcome::Unanswered,
        }
    }

    pub async fn last_answer(&mut self) -> CommitOutcome {
        match self.0.take() {
            Some(answer) => answer.await.unwrap_or(CommitOutcome::Unknown),
            None => CommitOutcome::NotCommitted(ended_early()),
        }
    }
}

/// Where each changed column of `set` stands among the compared ones.
pub(crate) fn positions(changed: &[String], compared: &[String]) -> Option<Vec<usize>> {
    changed
        .iter()
        .map(|name| compared.iter().position(|other| other == name))
        .collect()
}

/// The keys of a set, in its order.
pub(crate) fn keys_of(set: &ChangeSet) -> impl Iterator<Item = &[StoredValue]> {
    set.rows.iter().map(|row| row.key.as_slice())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    fn mark(text: &str) -> Mark {
        Some(hex(&Sha256::digest(text.as_bytes())))
    }

    fn matched(marks: Vec<Mark>) -> Matched {
        Matched {
            key: vec![StoredValue::Integer(1)],
            after: vec![StoredValue::Null; marks.len()],
            marks,
        }
    }

    fn standing(marks: Vec<Mark>) -> Option<Standing> {
        Some(Standing {
            before: Ok(vec![StoredValue::Null]),
            marks: Marks(marks),
        })
    }

    #[test]
    fn rows_that_differ_in_a_missing_value_or_in_where_a_value_ends_have_other_digests() {
        let rows = [
            [None, mark("")],
            [mark(""), None],
            [mark("-"), mark("")],
            [mark("ab"), mark("c")],
            [mark("a"), mark("bc")],
        ];
        let digests: Vec<RowDigest> = rows
            .iter()
            .map(|m| Marks(m.to_vec()).print().digest)
            .collect();
        for (at, one) in digests.iter().enumerate() {
            assert!(!digests[at + 1..].contains(one), "row {at}");
        }
    }

    #[test]
    fn a_digest_with_other_values_is_the_digest_of_the_changed_row() {
        let before = Marks(vec![mark("1"), None, mark("3")]);
        let after = Marks(vec![mark("9"), None, None]);
        assert_eq!(
            before.print_with(&[2, 0], &[None, mark("9")]),
            after.print()
        );
    }

    #[test]
    fn a_column_that_the_table_sets_is_no_change_on_its_own() {
        let row = || standing(vec![mark("id"), mark("same"), mark("old time")]);
        let stamped = |value: &str| matched(vec![mark(value), mark("new time")]);
        let (none, unchanged) =
            changed_rows(vec![stamped("same")], vec![row()], &[1, 2], 1).unwrap();
        assert_eq!((none.len(), unchanged), (0, 1));

        let both = vec![stamped("same"), stamped("other")];
        let (rows, unchanged) = changed_rows(both, vec![row(), row()], &[1, 2], 1).unwrap();
        assert_eq!((rows.len(), unchanged), (1, 1));
        let expected = Marks(vec![mark("id"), mark("other"), mark("new time")]);
        assert_eq!(rows[0].digest_after, expected.print().digest);
    }

    /// Digests and definitions are kept with the way back of a change, so their bytes are fixed.
    #[test]
    fn definitions_and_digests_keep_their_bytes() {
        let mut named = Definition::new(b"mysql");
        for part in ["app", "users", "id"] {
            named.add(part);
        }
        assert_eq!(
            named.finish(),
            "cfc3ca3706269b6a18a2a454163b02f84fe43b78484c2334496f48a62620754d"
        );
        let mut numbered = Definition::new(&16384u32.to_le_bytes());
        for part in ["id", "23 -1 true 100", "CHECK ((id > 0))"] {
            numbered.add(part);
        }
        assert_eq!(
            numbered.finish(),
            "c01e9f46684c50c1da7f09066427a5f9db2ae4393c704e75f7f6d5fea5e87451"
        );

        let row = Marks(vec![mark("abc"), None, mark("1")]);
        assert_eq!(
            row.print().digest.0,
            "9b68038f9763874e4f076bfe505f862535236f95a6004c95e7be2ac936884264"
        );
        assert_eq!(
            row.print_with(&[2, 0], &[None, mark("x")]).digest.0,
            "0769aeef256b5ac2f7cde2d3b9bfa0bcf0ebe9237f93c18743f8f8fbc7b5d528"
        );
    }

    #[test]
    fn a_change_of_no_row_that_differs_is_refused_and_any_other_is_ready() {
        let facts = || Facts {
            action: ChangeAction::Update,
            filled_in: Vec::new(),
            inverse_sql: None,
            table: TableRef {
                schema: "s".to_owned(),
                name: "t".to_owned(),
            },
            key_columns: vec!["id".to_owned()],
            changed_columns: vec!["a".to_owned()],
            sql: "UPDATE".to_owned(),
            definition: "d".to_owned(),
            compared_columns: Vec::new(),
        };
        assert_eq!(
            facts().resolve(Vec::new(), 3, Vec::new()),
            Resolved::refused(say::NOTHING_NEW)
        );
        let row = ChangedRow {
            key: vec![StoredValue::Integer(1)],
            before: vec![StoredValue::Null],
            after: vec![StoredValue::Text("x".to_owned())],
            digest_before: Marks(vec![None]).print().digest,
            digest_after: Marks(vec![mark("x")]).print().digest,
            columns_before: ColumnMarks::default(),
            columns_after: ColumnMarks::default(),
        };
        let Resolved::Ready { set, unchanged, .. } = facts().resolve(vec![row], 3, Vec::new())
        else {
            panic!("a change was expected");
        };
        assert_eq!(
            (set.rows.len(), unchanged, set.sql.as_str()),
            (1, 3, "UPDATE")
        );
    }

    #[tokio::test]
    async fn a_late_answer_to_a_commit_is_heard_and_none_at_all_is_unknown() {
        let second = Duration::from_millis(20);
        let after = |time: Duration| async move {
            tokio::time::sleep(time).await;
            CommitOutcome::Committed
        };
        let mut late = Commit::default();
        let outcome = late.ask(after(second * 3), second, second * 9).await;
        assert_eq!(outcome, CommitOutcome::Unanswered);
        assert_eq!(late.last_answer().await, CommitOutcome::Committed);

        let mut never = Commit::default();
        let outcome = never.ask(after(second * 99), second, second * 9).await;
        assert_eq!(outcome, CommitOutcome::Unanswered);
        assert_eq!(never.last_answer().await, CommitOutcome::Unknown);
    }
}
