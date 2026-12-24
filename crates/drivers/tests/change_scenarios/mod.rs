#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! What PostgreSQL and MySQL do with a reviewed change, written once. Each engine fills in
//! [`Engine`] with its fixture and its dialect, and runs the scenarios under its own test names
//! with [`scenarios!`]. What only one engine does is in the file of that engine.

mod rows;

pub use rows::*;

use crate::common::proxy::{Line, Proxy};
use mirno_contracts::{Cell, ChangeAction, Dialect};
use mirno_drivers::{
    ChangeRequest, ChangeSet, ChangeWriter, CommitOutcome, Compared, Credentials, DriverError,
    Endpoint, NotApplied, ReadScope, Resolved, RowState, ServerIdentity, Session, StoredValue,
    WriteLimits, WriteRights, check_writer, open_writer,
};
use mirno_fixtures::Login;
use std::{
    fmt::Debug,
    time::{Duration, Instant},
};

pub const VALUE_MAX: usize = 100;

pub const DEACTIVATE: &str = "UPDATE accounts SET status = 'inactive' WHERE seats < 8";

/// A change to a table, as people write it for one dialect.
pub fn request(dialect: Dialect, text: &str) -> ChangeRequest {
    ChangeRequest {
        statement: mirno_policy::read_change(dialect, text).unwrap(),
        scope: ReadScope::default(),
        rows_max: 100,
        value_max_bytes: VALUE_MAX,
        timeout: Duration::from_secs(5),
    }
}

/// No more than the change needs.
pub fn rights_for(set: &ChangeSet) -> WriteRights {
    match set.action {
        ChangeAction::Update => WriteRights::UpdateRows,
        ChangeAction::Insert | ChangeAction::Delete => WriteRights::EveryRow,
    }
}

pub fn cells(values: &[StoredValue]) -> Vec<Cell> {
    values.iter().map(StoredValue::cell).collect()
}

/// A statement that is valid in every dialect here and that would reach every row if it ran.
const ALL_ROWS: &str = " OR 1 = 1";

/// The fixture of one engine: a database with the tables of the scenarios (`accounts` above all,
/// with the rows 104, 118, 203 and 300), a reader that is the session of the database and an
/// account for changes, and what only the engine knows how to do.
pub trait Engine: Sized {
    /// Every row of a table as the engine writes it.
    type Dump: PartialEq + Debug;
    /// Another session that holds a row of `accounts` until it is let go.
    type Held;

    const DIALECT: Dialect;
    const LIMITS: WriteLimits;
    /// How long a server that stops answering may hold the caller.
    const STOPPED_ANSWERING_WITHIN: Duration;
    /// Lists the ids of the accounts that are inactive, as one text.
    const LIST_INACTIVE: &'static str;
    /// Puts the row 118 of `accounts` back as it was after a change of it.
    const RESTORE_ROW_118: &'static str;

    async fn new() -> Self;
    /// The account for changes, which only updates rows.
    fn writer_login(&self) -> &Login;
    /// One that adds and deletes rows as well.
    fn row_login(&self) -> &Login;
    async fn reader(&self) -> Box<dyn Session>;
    fn endpoint(&self, login: &Login, port: Option<u16>) -> Endpoint;
    fn credentials(&self, login: &Login) -> Credentials;
    /// Runs a script as the owner of the database.
    async fn sql(&self, text: &str);
    async fn value(&self, text: &str) -> Option<String>;
    async fn dump(&self, table: &str) -> Self::Dump;
    /// The statement that [`DEACTIVATE`] is kept as.
    fn deactivate_sql(&self) -> String;
    async fn proxy(&self) -> Proxy;

    /// Edits of row 118 after the review of [`DEACTIVATE`], and how the row stands to the change.
    fn conflicting_edits() -> &'static [(&'static str, RowState, &'static [&'static str])];
    /// Alterations of `accounts` and how to undo each.
    fn alterations() -> &'static [(&'static str, &'static str)];
    /// Changes that are refused, and a part of the reason.
    fn refused_changes() -> &'static [(&'static str, &'static str)];
    /// Changes of `kinds` to a value that its column would not take, and a part of the reason.
    fn refused_values() -> &'static [(&'static str, &'static str)];
    /// Rows that are not added or deleted, and a part of the reason.
    fn refused_rows() -> &'static [(&'static str, &'static str)];
    /// Prepares what [`Self::rule_breaks`] needs.
    async fn prepare_rules(&self);
    /// Changes that break a rule of the table, a part of the reason that tells which rule, and a
    /// text that the reason must not have.
    fn rule_breaks() -> &'static [(&'static str, &'static str, Option<&'static str>)];

    async fn hold_a_row(&self) -> Self::Held;
    async fn let_go(held: Self::Held);
    /// While a writer holds rows and table: others cannot write them or alter the table, and can
    /// write other rows.
    async fn others_are_kept_out(&self);
    /// Ends the connections of the account for changes.
    async fn end_writers(&self);
    /// What the commit says after its connection ended.
    fn after_lost_connection(outcome: &CommitOutcome);
    /// Fails unless an update of a row of `accounts` goes through at once. A writer that is gone
    /// holds no lock.
    async fn rows_are_free(&self);

    async fn identity(&self) -> ServerIdentity {
        self.reader().await.identity().clone()
    }

    async fn resolve(&self, text: &str) -> Result<Resolved, DriverError> {
        self.reader()
            .await
            .resolve_change(request(Self::DIALECT, text))
            .await
    }

    async fn ready(&self, text: &str) -> ChangeSet {
        self.ready_with_notes(text).await.0
    }

    async fn ready_with_notes(&self, text: &str) -> (ChangeSet, Vec<String>) {
        match self.resolve(text).await {
            Ok(Resolved::Ready { set, notes, .. }) => (*set, notes),
            Ok(Resolved::Refused { reason }) => panic!("{text}: {reason}"),
            Err(error) => panic!("{text}: {error:?}"),
        }
    }

    async fn reason(&self, text: &str) -> String {
        if let Err(error) = mirno_policy::read_change(Self::DIALECT, text) {
            return error.message;
        }
        match self.resolve(text).await {
            Ok(Resolved::Refused { reason }) => reason,
            Ok(Resolved::Ready { set, .. }) => panic!("{text} was accepted: {:?}", set.rows),
            Err(error) => error.message,
        }
    }

    async fn open_as(
        &self,
        login: &Login,
        set: &ChangeSet,
        limits: WriteLimits,
    ) -> Result<Box<dyn ChangeWriter>, DriverError> {
        open_writer(
            &self.endpoint(login, None),
            &self.credentials(login),
            &self.identity().await,
            rights_for(set),
            set.clone(),
            limits,
        )
        .await
    }

    async fn writer(&self, set: &ChangeSet) -> Box<dyn ChangeWriter> {
        self.open_as(self.login_for(set), set, Self::LIMITS)
            .await
            .unwrap()
    }

    fn login_for(&self, set: &ChangeSet) -> &Login {
        match rights_for(set) {
            WriteRights::UpdateRows => self.writer_login(),
            WriteRights::EveryRow => self.row_login(),
        }
    }

    async fn check(&self, login: &Login) -> Result<(), DriverError> {
        check_writer(
            &self.endpoint(login, None),
            &self.credentials(login),
            &self.identity().await,
            WriteRights::UpdateRows,
        )
        .await
    }

    async fn write(&self, set: &ChangeSet) -> CommitOutcome {
        let mut writer = self.writer(set).await;
        if let Err(why) = writer.apply().await {
            panic!("{}: {why:?}", set.sql);
        }
        writer.commit().await
    }

    /// Why the writer did not write `set`.
    async fn failure(&self, set: &ChangeSet) -> String {
        match self.writer(set).await.apply().await {
            Err(NotApplied::Failed(error)) => error.message,
            other => panic!("{}: {other:?}", set.sql),
        }
    }

    async fn compare(&self, set: &ChangeSet) -> Compared {
        self.reader()
            .await
            .compare_change(set.clone(), VALUE_MAX, Duration::from_secs(5))
            .await
            .unwrap()
    }

    async fn states(&self, set: &ChangeSet) -> Vec<RowState> {
        match self.compare(set).await {
            Compared::Rows(rows) => rows.iter().map(|row| row.state).collect(),
            Compared::TableChanged => panic!("the table changed"),
        }
    }

    async fn writer_through(
        &self,
        proxy: &Proxy,
        set: &ChangeSet,
        limits: WriteLimits,
    ) -> Box<dyn ChangeWriter> {
        let login = self.login_for(set);
        open_writer(
            &self.endpoint(login, Some(proxy.port)),
            &self.credentials(login),
            &self.identity().await,
            rights_for(set),
            set.clone(),
            limits,
        )
        .await
        .unwrap()
    }

    async fn wait_until_written(&self, set: &ChangeSet) {
        for _ in 0..100 {
            if self.states(set).await[0] == RowState::After {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the change never arrived");
    }
}

pub async fn a_change_is_fixed_written_and_taken_back<E: Engine>() {
    let db = E::new().await;
    let before = db.dump("accounts").await;
    let Resolved::Ready {
        set,
        unchanged,
        notes,
    } = db.resolve(DEACTIVATE).await.unwrap()
    else {
        panic!("refused")
    };
    assert_eq!((set.rows.len(), unchanged, notes.len()), (2, 1, 0));
    assert_eq!(set.key_columns, ["id"]);
    assert_eq!(set.changed_columns, ["status"]);
    assert_eq!(cells(&set.rows[0].key), [Cell::int(104)]);
    assert_eq!(cells(&set.rows[0].before), [Cell::text("active")]);
    assert_eq!(cells(&set.rows[0].after), [Cell::text("inactive")]);
    assert_eq!(set.sql, db.deactivate_sql());
    assert_eq!(db.dump("accounts").await, before);

    assert_eq!(db.write(&set).await, CommitOutcome::Committed);
    assert_eq!(db.states(&set).await, [RowState::After; 2]);
    assert_eq!(db.value(E::LIST_INACTIVE).await.unwrap(), "104,118,300");
    assert_eq!(db.write(&set.inverse()).await, CommitOutcome::Committed);
    assert_eq!(db.dump("accounts").await, before);
    // The value of a column that the reading account may not see is not in what is kept.
    assert!(!serde_json::to_string(&set).unwrap().contains("SENTINEL"));
}

pub async fn values_a_column_would_not_take_are_refused_before_a_review<E: Engine>() {
    let db = E::new().await;
    let long = format!("extra = '{}'", "x".repeat(VALUE_MAX + 1));
    let wide = format!("extra = '{}'", "č".repeat(60));
    let too_long = [long, wide].map(|assignment| {
        (
            format!("UPDATE kinds SET {assignment}"),
            "longer than 100 bytes",
        )
    });
    let cases = E::refused_values()
        .iter()
        .map(|&(sql, part)| (sql.to_owned(), part))
        .chain(too_long);
    for (sql, part) in cases {
        let reason = db.reason(&sql).await;
        assert!(reason.contains(part), "{sql}: {reason}");
        assert!(!reason.contains("character"), "{sql}: {reason}");
    }
}

pub async fn tables_whose_changes_reach_further_are_refused<E: Engine>() {
    let db = E::new().await;
    for &(sql, part) in E::refused_changes() {
        let reason = db.reason(sql).await;
        assert!(reason.contains(part), "{sql}: {reason}");
    }
}

pub async fn a_row_that_changed_since_the_review_stops_everything<E: Engine>() {
    let db = E::new().await;
    let set = db.ready(DEACTIVATE).await;
    for &(edit, now, changed) in E::conflicting_edits() {
        db.sql(edit).await;
        let left = db.dump("accounts").await;
        let mut writer = db.writer(&set).await;
        let Err(NotApplied::Conflict(rows)) = writer.apply().await else {
            panic!("{edit} went unnoticed");
        };
        assert_eq!(rows[0].state, RowState::Before, "{edit}");
        assert_eq!(rows[1].state, now, "{edit}");
        assert_eq!(rows[1].changed, changed, "{edit}");
        assert_eq!(rows[1].values.is_none(), edit.starts_with("DELETE"));
        assert!(matches!(
            writer.commit().await,
            CommitOutcome::NotCommitted(_)
        ));
        assert_eq!(db.dump("accounts").await, left);
        db.sql(E::RESTORE_ROW_118).await;
    }
}

pub async fn a_table_that_was_altered_since_the_review_is_left_alone<E: Engine>() {
    let db = E::new().await;
    let set = db.ready(DEACTIVATE).await;
    for &(alter, undo) in E::alterations() {
        db.sql(alter).await;
        let outcome = db.writer(&set).await.apply().await;
        assert_eq!(outcome, Err(NotApplied::TableChanged), "{alter}");
        assert_eq!(db.compare(&set).await, Compared::TableChanged, "{alter}");
        db.sql(undo).await;
    }
    assert_eq!(db.write(&set).await, CommitOutcome::Committed);
}

pub async fn nobody_can_write_the_rows_or_alter_the_table_between_the_check_and_the_commit<
    E: Engine,
>() {
    let db = E::new().await;
    let set = db.ready(DEACTIVATE).await;
    let mut writer = db.writer(&set).await;
    writer.apply().await.unwrap();
    db.others_are_kept_out().await;
    assert_eq!(writer.commit().await, CommitOutcome::Committed);
    assert_eq!(db.states(&set).await, [RowState::After; 2]);
}

pub async fn a_writer_waits_for_another_one_and_then_sees_what_it_left<E: Engine>() {
    let db = E::new().await;
    let set = db.ready(DEACTIVATE).await;
    let held = db.hold_a_row().await;
    let started = Instant::now();
    let why = db.failure(&set).await;
    assert!(why.contains("Another session"), "{why}");
    assert!(started.elapsed() < Duration::from_secs(4));

    let patient = WriteLimits {
        lock: Duration::from_secs(4),
        ..E::LIMITS
    };
    let mut writer = db.open_as(db.writer_login(), &set, patient).await.unwrap();
    let (outcome, ()) = tokio::join!(writer.apply(), async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        E::let_go(held).await;
    });
    assert!(
        matches!(outcome, Err(NotApplied::Conflict(_))),
        "{outcome:?}"
    );
}

pub async fn of_two_approvals_of_the_same_rows_one_wins<E: Engine>() {
    let db = E::new().await;
    let one = db.ready(DEACTIVATE).await;
    let two = db
        .ready("UPDATE accounts SET note = 'two' WHERE id = 104")
        .await;
    let patient = WriteLimits {
        lock: Duration::from_secs(4),
        ..E::LIMITS
    };
    let mut writers = [
        db.open_as(db.writer_login(), &one, patient).await.unwrap(),
        db.open_as(db.writer_login(), &two, patient).await.unwrap(),
    ];
    let [first, second] = &mut writers;
    let both = async |writer: &mut Box<dyn ChangeWriter>| match writer.apply().await {
        Ok(_) => writer.commit().await == CommitOutcome::Committed,
        Err(NotApplied::Conflict(_)) => false,
        Err(other) => panic!("{other:?}"),
    };
    let (a, b) = tokio::join!(both(first), both(second));
    assert!(a ^ b, "{a} {b}");
}

pub async fn a_change_is_undone_when_nobody_commits_it<E: Engine>() {
    let db = E::new().await;
    let set = db.ready(DEACTIVATE).await;
    let mut writer = db.writer(&set).await;
    writer.apply().await.unwrap();
    drop(writer);
    assert_eq!(db.states(&set).await, [RowState::Before; 2]);
    // The locks went with it.
    db.rows_are_free().await;
}

pub async fn a_connection_that_ends_before_the_commit_leaves_nothing<E: Engine>() {
    let db = E::new().await;
    let set = db.ready(DEACTIVATE).await;
    let mut writer = db.writer(&set).await;
    writer.apply().await.unwrap();
    db.end_writers().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    E::after_lost_connection(&writer.commit().await);
    assert_eq!(db.states(&set).await, [RowState::Before; 2]);
}

pub async fn values_that_break_a_rule_are_undone_with_the_reason<E: Engine>() {
    let db = E::new().await;
    db.prepare_rules().await;
    for &(sql, part, hidden) in E::rule_breaks() {
        let set = db.ready(sql).await;
        let why = db.failure(&set).await;
        assert!(why.contains(part), "{why}");
        if let Some(hidden) = hidden {
            assert!(!why.contains(hidden), "{why}");
        }
        assert_eq!(db.states(&set).await, [RowState::Before]);
    }
}

pub async fn a_writer_of_another_database_is_refused<E: Engine>() {
    let (one, other) = (E::new().await, E::new().await);
    let set = one.ready(DEACTIVATE).await;
    let login = other.writer_login();
    let error = open_writer(
        &other.endpoint(login, None),
        &other.credentials(login),
        &one.identity().await,
        WriteRights::UpdateRows,
        set,
        E::LIMITS,
    )
    .await
    .err()
    .unwrap();
    assert_eq!(error.code, mirno_contracts::ErrorCode::IdentityMismatch);
}

pub async fn a_commit_whose_answer_is_lost_is_not_known_to_have_happened<E: Engine>() {
    let db = E::new().await;
    let set = db.ready(DEACTIVATE).await;
    let proxy = db.proxy().await;
    let mut writer = db.writer_through(&proxy, &set, E::LIMITS).await;
    writer.apply().await.unwrap();
    proxy.line.send(Line::Held).unwrap();
    let (outcome, ()) = tokio::join!(writer.commit(), async {
        db.wait_until_written(&set).await;
        proxy.line.send(Line::Cut).unwrap();
    });
    assert_eq!(outcome, CommitOutcome::Unknown);
    assert_eq!(db.states(&set).await, [RowState::After; 2]);
}

pub async fn an_answer_that_comes_late_is_still_heard<E: Engine>() {
    let db = E::new().await;
    let set = db.ready(DEACTIVATE).await;
    let proxy = db.proxy().await;
    let limits = WriteLimits {
        commit: Duration::from_millis(200),
        ..E::LIMITS
    };
    let mut writer = db.writer_through(&proxy, &set, limits).await;
    writer.apply().await.unwrap();
    proxy.line.send(Line::Held).unwrap();
    assert_eq!(writer.commit().await, CommitOutcome::Unanswered);
    let (outcome, ()) = tokio::join!(writer.last_answer(), async {
        db.wait_until_written(&set).await;
        proxy.line.send(Line::Open).unwrap();
    });
    assert_eq!(outcome, CommitOutcome::Committed);
}

pub async fn a_server_that_stops_answering_does_not_hold_the_caller<E: Engine>() {
    let db = E::new().await;
    let set = db.ready(DEACTIVATE).await;
    let proxy = db.proxy().await;
    let limits = WriteLimits {
        write: Duration::from_millis(500),
        ..E::LIMITS
    };
    let mut writer = db.writer_through(&proxy, &set, limits).await;
    proxy.line.send(Line::Held).unwrap();
    let started = Instant::now();
    assert!(matches!(writer.apply().await, Err(NotApplied::Failed(_))));
    assert!(
        started.elapsed() < E::STOPPED_ANSWERING_WITHIN,
        "{:?}",
        started.elapsed()
    );
    assert!(matches!(
        writer.commit().await,
        CommitOutcome::NotCommitted(_)
    ));
    assert_eq!(db.states(&set).await, [RowState::Before; 2]);
}

/// A statement that was changed after the review is not run, whatever it would do.
pub async fn a_statement_that_was_changed_after_the_review_is_not_run<E: Engine>() {
    let db = E::new().await;
    let before = db.dump("accounts").await;
    let mut set = db.ready(DEACTIVATE).await;
    set.sql.push_str(ALL_ROWS);
    let outcome = db.writer(&set).await.apply().await;
    assert_eq!(outcome, Err(NotApplied::TableChanged));
    assert_eq!(db.dump("accounts").await, before);
}

/// The tests of one engine. Each is a scenario above under its own name, run on that engine.
#[macro_export]
macro_rules! scenarios {
    ($engine:ty: $($name:ident),+ $(,)?) => {
        $(
            #[tokio::test]
            #[ignore = "needs a server"]
            async fn $name() {
                $crate::change_scenarios::$name::<$engine>().await;
            }
        )+
    };
}
