#![allow(dead_code, reason = "each test binary uses a different part")]
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

pub mod proxy;

use mirno_contracts::{Cell, ColumnType, QueryParam, ResultColumn, defaults};
use mirno_drivers::{
    Credentials, DriverError, DriverEvent, Endpoint, LongValues, QueryStats, ReadQuery, ReadScope,
    Session, SessionRole, StatementNames, connect,
};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};
use tempfile::TempDir;
use tokio::sync::mpsc;

/// Fixture files shared by read-only tests. They are never modified.
pub fn fixture_dir() -> &'static Path {
    static DIR: OnceLock<TempDir> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = tempfile::tempdir().expect("temp dir");
        mirno_fixtures::build_sqlite(dir.path()).expect("build fixtures");
        dir
    })
    .path()
}

/// Production plus the million-row table. Built once per test binary.
pub fn big_fixture_dir() -> &'static Path {
    static DIR: OnceLock<TempDir> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = tempfile::tempdir().expect("temp dir");
        mirno_fixtures::build_sqlite(dir.path()).expect("build fixtures");
        mirno_fixtures::add_activity_samples(
            &dir.path().join("lumen_production.sqlite"),
            mirno_fixtures::ACTIVITY_SAMPLE_ROWS,
        )
        .expect("add samples");
        dir
    })
    .path()
}

pub fn production() -> PathBuf {
    fixture_dir().join("lumen_production.sqlite")
}

pub async fn open(path: &Path) -> Box<dyn Session> {
    connect(
        &Endpoint::Sqlite {
            path: path.to_path_buf(),
        },
        &Credentials::default(),
        SessionRole::AgentReader,
    )
    .await
    .expect("connect")
}

pub async fn try_open(path: &Path) -> Result<Box<dyn Session>, DriverError> {
    connect(
        &Endpoint::Sqlite {
            path: path.to_path_buf(),
        },
        &Credentials::default(),
        SessionRole::AgentReader,
    )
    .await
}

/// A query with the agent limits. `names` is what an engine that needs the SQL check's words
/// gets (PostgreSQL); the others ignore it.
pub fn query_for(sql: &str, names: Option<StatementNames>) -> ReadQuery {
    let limits = &defaults().limits;
    ReadQuery {
        sql: sql.to_owned(),
        params: Vec::new(),
        timeout: Duration::from_millis(limits.agent.timeout_ms),
        max_rows: limits.agent.max_rows,
        max_bytes: limits.agent.max_bytes,
        batch_rows: limits.batch.max_rows,
        batch_bytes: limits.batch.max_bytes,
        cell_preview_bytes: limits.cell_preview_bytes,
        long_values: LongValues {
            value_max_bytes: limits.long_values.value_max_bytes,
            total_max_bytes: limits.long_values.result_max_bytes,
        },
        scope: ReadScope::default(),
        names,
    }
}

pub fn read_query(sql: &str) -> ReadQuery {
    query_for(sql, None)
}

/// A parameter that may have no value, for the tests of missing bindings.
pub fn bind(label: &str, param_type: ColumnType, value: Option<Cell>) -> QueryParam {
    QueryParam {
        label: label.to_owned(),
        param_type,
        value,
    }
}

pub fn param(label: &str, param_type: ColumnType, value: Cell) -> QueryParam {
    bind(label, param_type, Some(value))
}

/// A parameter whose type the engine decides.
pub fn untyped(value: Cell) -> QueryParam {
    param("p", ColumnType::Unknown, value)
}

pub fn text_param(value: &str) -> QueryParam {
    param("p", ColumnType::Text, Cell::text(value))
}

#[derive(Debug)]
pub struct Collected {
    pub events: Vec<DriverEvent>,
    pub columns: Vec<ResultColumn>,
    pub rows: Vec<Vec<Cell>>,
    pub batches: Vec<Vec<Vec<Cell>>>,
    /// The row in its batch, the column and the whole text of the cells that were cut.
    pub long: Vec<(usize, usize, String)>,
    pub stats: QueryStats,
}

/// Runs a query and keeps every event the driver sent, whether or not it failed. A refusal that
/// came after rows were handed over is a leak, and only this shows it.
pub async fn run_query_raw(
    session: &mut dyn Session,
    query: ReadQuery,
) -> (Result<QueryStats, DriverError>, Vec<DriverEvent>) {
    let (tx, mut rx) = mpsc::channel(8);
    let collect = async {
        let mut events = Vec::new();
        while let Some(event) = rx.recv().await {
            events.push(event);
        }
        events
    };
    tokio::join!(session.query(query, tx), collect)
}

pub async fn run_query(
    session: &mut dyn Session,
    query: ReadQuery,
) -> Result<Collected, DriverError> {
    let (result, events) = run_query_raw(session, query).await;
    let stats = result?;
    let mut columns = Vec::new();
    let mut rows = Vec::new();
    let mut batches = Vec::new();
    let mut long = Vec::new();
    let mut seen_columns = 0;
    for (index, event) in events.iter().enumerate() {
        match event {
            DriverEvent::Columns(c) => {
                assert_eq!(index, 0, "Columns must come first");
                seen_columns += 1;
                columns.clone_from(c);
            }
            DriverEvent::Rows(r) => {
                rows.extend(r.rows.iter().cloned());
                batches.push(r.rows.clone());
                long.extend(r.long.iter().map(|l| (l.row, l.column, l.text.clone())));
            }
        }
    }
    assert_eq!(seen_columns, 1, "Columns must be emitted exactly once");
    Ok(Collected {
        events,
        columns,
        rows,
        batches,
        long,
        stats,
    })
}

pub async fn run(session: &mut dyn Session, sql: &str) -> Result<Collected, DriverError> {
    run_query(session, read_query(sql)).await
}

/// The first cell of the first row.
pub async fn first_cell(session: &mut dyn Session, query: ReadQuery) -> Cell {
    run_query(session, query).await.expect("query").rows[0][0].clone()
}

pub async fn scalar(session: &mut dyn Session, sql: &str) -> Cell {
    first_cell(session, read_query(sql)).await
}

/// A content hash plus size and modification time, so any change to the file is noticed.
pub fn fingerprint(path: &Path) -> (u64, u64, std::time::SystemTime) {
    let bytes = std::fs::read(path).expect("read");
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    let metadata = std::fs::metadata(path).expect("metadata");
    (
        hasher.finish(),
        metadata.len(),
        metadata.modified().expect("mtime"),
    )
}

pub fn directory_listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("read dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

pub fn make_db(dir: &Path, name: &str, sql: &str) -> PathBuf {
    let path = dir.join(name);
    let db = rusqlite::Connection::open(&path).expect("create");
    db.execute_batch(sql).expect("schema");
    drop(db);
    path
}
