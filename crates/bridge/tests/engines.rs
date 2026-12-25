//! The same reporting scenario and the same refusals on SQLite, PostgreSQL and MySQL, through the
//! real service. The server versions need `pnpm test:servers`.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

use mirno_agents::simulator::{SIMULATOR_ID, Simulator};
use mirno_bridge::bridge_config;
use mirno_bridge::server::FixtureConfirmation;
use mirno_contracts::*;
use mirno_core::{ClientSession, Service, ServiceConfig};
use mirno_drivers::{Endpoint, Secret};
use mirno_fixtures::{PRODUCTION_WEEKLY_SIGNUPS, PROJECT_LUMEN, Servers};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::sync::mpsc;

const PRODUCTION: &str = "con_lumen_production";
/// A stuck step fails here instead of waiting for the service's own, much longer, limits.
const TEST_LIMIT: Duration = Duration::from_secs(60);
const DATABASE: &str = "lumen_production";
const TABLES: &[&str] = &[
    "accounts",
    "events",
    "ledger_entries",
    "memberships",
    "import_log",
    "audited_settings",
    "settings_audit",
];

struct Rig {
    dialect: Dialect,
    service: Arc<Service>,
    session: ClientSession,
    events: mpsc::Receiver<ServiceEvent>,
    data: tempfile::TempDir,
}

impl Rig {
    async fn start(dialect: Dialect) -> Self {
        Self::start_with(dialect, |_| {}).await
    }

    /// `change` can point the connections at something else before the service starts.
    async fn start_with(dialect: Dialect, change: impl FnOnce(&mut ServiceConfig)) -> Self {
        let data = tempfile::tempdir().unwrap();
        let mut config = bridge_config(
            data.path(),
            FixtureConfirmation::new(true),
            dialect,
            Servers::from_env().ok(),
            None,
        )
        .unwrap();
        change(&mut config);
        let service = Service::start(config).await.unwrap();
        let (session, events) = service.open_session();
        Self {
            dialect,
            service,
            session,
            events,
            data,
        }
    }

    async fn ask(&self, request: Request) -> Result<Response, ServiceError> {
        let envelope = RequestEnvelope {
            protocol: PROTOCOL_VERSION,
            request_id: "engines".into(),
            request,
        };
        match self.session.handle(envelope).await.outcome {
            Outcome::Ok { response } => Ok(*response),
            Outcome::Error { error } => Err(error),
        }
    }

    async fn next(&mut self) -> ServiceEvent {
        tokio::time::timeout(Duration::from_secs(30), self.events.recv())
            .await
            .expect("no event in time")
            .expect("events ended")
    }

    async fn thread(&self) -> ThreadId {
        match self
            .ask(Request::CreateThread {
                project_id: PROJECT_LUMEN.into(),
                title: None,
            })
            .await
            .unwrap()
        {
            Response::CreateThread { thread } => thread.id,
            other => panic!("{other:?}"),
        }
    }

    /// Sends one of the simulator's prompts and allows what it asks for.
    async fn turn(&mut self, about: &str) -> (Thread, usize) {
        let text = Simulator::example_prompts()
            .iter()
            .find(|p| p.contains(about))
            .expect("prompt")
            .clone();
        self.question(text, vec![]).await
    }

    async fn question(&mut self, text: String, attachments: Vec<ArtifactId>) -> (Thread, usize) {
        self.question_about(text, attachments, None).await
    }

    async fn question_about(
        &mut self,
        text: String,
        attachments: Vec<ArtifactId>,
        about: Option<Subject>,
    ) -> (Thread, usize) {
        let thread_id = self.thread().await;
        self.ask(Request::SendPrompt {
            thread_id: thread_id.clone(),
            connection_id: PRODUCTION.into(),
            provider_id: SIMULATOR_ID.into(),
            model: None,
            effort: None,
            text,
            summary: None,
            attachments,
            about,
        })
        .await
        .unwrap();
        let mut asked = 0;
        loop {
            let ServiceEvent::Agent { event } = self.next().await else {
                continue;
            };
            match event {
                AgentEvent::AccessRequested { request, .. } => {
                    asked += 1;
                    self.ask(Request::ResolveAccess {
                        access_request_id: request.id,
                        allow: true,
                        denied_columns: vec![],
                    })
                    .await
                    .unwrap();
                }
                AgentEvent::TurnFinished { outcome, error, .. } => {
                    assert_eq!(outcome, TurnOutcome::Completed, "{error:?}");
                    break;
                }
                _ => {}
            }
        }
        match self.ask(Request::GetThread { thread_id }).await.unwrap() {
            Response::GetThread { thread } => (thread, asked),
            other => panic!("{other:?}"),
        }
    }

    async fn artifact(&self, id: &ArtifactId) -> Artifact {
        match self
            .ask(Request::GetArtifact {
                artifact_id: id.clone(),
            })
            .await
            .unwrap()
        {
            Response::GetArtifact { artifact } => artifact,
            other => panic!("{other:?}"),
        }
    }

    async fn rows(&self, summary: &ResultSummary) -> Vec<Vec<Cell>> {
        let mut rows = Vec::new();
        for sequence in 0..summary.pages {
            match self
                .ask(Request::GetPage {
                    result_id: summary.result_id.clone(),
                    sequence,
                })
                .await
                .unwrap()
            {
                Response::GetPage { page } => rows.extend(page.rows),
                other => panic!("{other:?}"),
            }
        }
        rows
    }

    async fn tab(&self, sql: &str) -> ArtifactId {
        match self
            .ask(Request::CreateArtifact {
                connection_id: PRODUCTION.into(),
                thread_id: None,
                title: "Tab".into(),
                sql: sql.into(),
                params: vec![],
            })
            .await
            .unwrap()
        {
            Response::CreateArtifact { artifact } => artifact.id,
            other => panic!("{other:?}"),
        }
    }

    async fn begin(
        &self,
        tab: &ArtifactId,
        sql: &str,
        params: Vec<QueryParam>,
    ) -> Result<QueryId, ServiceError> {
        match self
            .ask(Request::RunArtifact {
                artifact_id: tab.clone(),
                sql: sql.into(),
                params,
            })
            .await?
        {
            Response::RunArtifact { query_id, .. } => Ok(query_id),
            other => panic!("{other:?}"),
        }
    }

    async fn outcome(&mut self, query: &QueryId) -> QueryEvent {
        loop {
            let ServiceEvent::Query { event } = self.next().await else {
                continue;
            };
            match &event {
                QueryEvent::Batch {
                    query_id, sequence, ..
                } if query_id == query => {
                    self.ask(Request::AcknowledgeBatch {
                        query_id: query.clone(),
                        sequence: *sequence,
                    })
                    .await
                    .unwrap();
                }
                QueryEvent::Finished { query_id, .. }
                | QueryEvent::Cancelled { query_id, .. }
                | QueryEvent::Failed { query_id, .. }
                    if query_id == query =>
                {
                    return event;
                }
                _ => {}
            }
        }
    }

    /// Runs SQL typed by a person and returns the summary and rows.
    async fn person(&mut self, sql: &str) -> Result<(ResultSummary, Vec<Vec<Cell>>), ServiceError> {
        self.person_with(sql, vec![]).await
    }

    async fn person_with(
        &mut self,
        sql: &str,
        params: Vec<QueryParam>,
    ) -> Result<(ResultSummary, Vec<Vec<Cell>>), ServiceError> {
        let tab = self.tab(sql).await;
        let query = self.begin(&tab, sql, params).await?;
        match self.outcome(&query).await {
            QueryEvent::Finished { summary, .. } => {
                let rows = self.rows(&summary).await;
                Ok((summary, rows))
            }
            QueryEvent::Failed { error, .. } => Err(error),
            other => panic!("{other:?}"),
        }
    }

    /// Runs SQL as an agent and allows whatever it has to ask for.
    async fn agent(&mut self, thread: &ThreadId, sql: &str) -> Result<String, ServiceError> {
        let host = self.service.tool_host(Actor::Agent {
            provider_id: SIMULATOR_ID.into(),
            thread_id: thread.clone(),
        });
        let sql = sql.to_owned();
        let mut call = tokio::spawn(async move {
            host.call(ToolCall::RunReadQuery {
                connection_id: PRODUCTION.into(),
                sql,
                params: vec![],
                title: "Check".into(),
                note: None,
            })
            .await
        });
        loop {
            let event = tokio::select! {
                done = &mut call => return done.unwrap().map(|output| output.text),
                event = self.next() => event,
            };
            if let ServiceEvent::Agent {
                event: AgentEvent::AccessRequested { request, .. },
            } = event
            {
                self.ask(Request::ResolveAccess {
                    access_request_id: request.id,
                    allow: true,
                    denied_columns: vec![],
                })
                .await
                .unwrap();
            }
        }
    }

    /// What the tables hold, read by an administrator over a connection of its own.
    async fn contents(&self) -> BTreeMap<String, String> {
        match self.dialect {
            Dialect::Sqlite => {
                let bytes =
                    std::fs::read(self.data.path().join("sample/lumen_production.sqlite")).unwrap();
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                std::hash::Hash::hash(&bytes, &mut hasher);
                let hash = std::hash::Hasher::finish(&hasher).to_string();
                BTreeMap::from([("file".to_owned(), hash)])
            }
            Dialect::Postgres => postgres_contents().await,
            Dialect::Mysql => mysql_contents().await,
        }
    }

    fn table(&self, name: &str) -> String {
        match self.dialect {
            Dialect::Postgres => format!("core.{name}"),
            _ => name.to_owned(),
        }
    }
}

async fn postgres_contents() -> BTreeMap<String, String> {
    let server = Servers::from_env().unwrap().postgres;
    let (client, connection) = tokio_postgres::Config::new()
        .host(&server.host)
        .port(server.port)
        .user(&server.admin.user)
        .password(&server.admin.password)
        .dbname(DATABASE)
        .connect(tokio_postgres::NoTls)
        .await
        .unwrap();
    tokio::spawn(connection);
    let mut out = BTreeMap::new();
    for table in TABLES {
        let sql = format!(
            "SELECT coalesce(md5(string_agg(t::text, '|' ORDER BY t::text)), '') FROM core.{table} t"
        );
        out.insert(
            (*table).to_owned(),
            client.query_one(&sql, &[]).await.unwrap().get(0),
        );
    }
    let objects = "SELECT count(*)::text FROM pg_class WHERE relnamespace = 'core'::regnamespace";
    out.insert(
        "objects".to_owned(),
        client.query_one(objects, &[]).await.unwrap().get(0),
    );
    out
}

async fn mysql_contents() -> BTreeMap<String, String> {
    use mysql_async::prelude::Queryable;
    let servers = Servers::from_env().unwrap();
    let server = servers.mysql;
    let tls = mysql_async::SslOpts::default()
        .with_root_certs(vec![servers.ca_file.into()])
        .with_disable_built_in_roots(true);
    let options = mysql_async::OptsBuilder::default()
        .ip_or_hostname(server.host)
        .tcp_port(server.port)
        .user(Some(server.admin.user))
        .pass(Some(server.admin.password))
        .db_name(Some(DATABASE))
        .prefer_socket(false)
        .ssl_opts(tls);
    let mut connection = mysql_async::Conn::new(options).await.unwrap();
    let mut out = BTreeMap::new();
    let sums: Vec<(String, u64)> = connection
        .query(format!("CHECKSUM TABLE {}", TABLES.join(", ")))
        .await
        .unwrap();
    for (table, sum) in sums {
        out.insert(table, sum.to_string());
    }
    let objects: u64 = connection
        .query_first(format!(
            "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = '{DATABASE}'"
        ))
        .await
        .unwrap()
        .unwrap();
    out.insert("objects".to_owned(), objects.to_string());
    connection.disconnect().await.unwrap();
    out
}

fn text_of(cell: &Cell) -> String {
    match cell {
        Cell::Text { v, .. }
        | Cell::Int { v }
        | Cell::Decimal { v }
        | Cell::Date { v }
        | Cell::Timestamp { v, .. } => v.clone(),
        other => panic!("{other:?}"),
    }
}

fn spoken(thread: &Thread) -> String {
    thread
        .messages
        .iter()
        .filter(|m| m.role == MessageRole::Agent)
        .flat_map(|m| &m.parts)
        .filter_map(|p| match p {
            MessagePart::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// The buttons of the Chart tab: the agent draws what the attached tab holds, by its own query.
async fn attached_tab_as_a_chart(dialect: Dialect) {
    let mut rig = Rig::start(dialect).await;
    // The reading accounts of the servers may see every column of it.
    let events = rig.table("events");
    // The limit keeps the tab short. A count is about the whole table.
    let cut = format!("SELECT * FROM {events} LIMIT 5;");
    let grouped =
        format!("SELECT kind, COUNT(*) AS actions FROM {events} GROUP BY kind -- by kind");
    let (total, _) = rig
        .person(&format!("SELECT id FROM {events}"))
        .await
        .unwrap();
    for (sql, question, kind) in [
        (
            &cut,
            "Count the rows by kind and show them as a chart.",
            ChartType::Bar,
        ),
        (
            &cut,
            "Pick the chart that shows the attached tab best, and prepare it.",
            ChartType::Line,
        ),
        (&grouped, "Show actions by kind as a chart.", ChartType::Bar),
    ] {
        let tab = rig.tab(sql).await;
        let query = rig.begin(&tab, sql, vec![]).await.unwrap();
        let ended = rig.outcome(&query).await;
        assert!(
            matches!(ended, QueryEvent::Finished { .. }),
            "{sql}: {ended:?}"
        );
        let (thread, _) = rig.question(question.to_owned(), vec![tab]).await;
        let text = spoken(&thread);
        let made = thread
            .artifact_ids
            .first()
            .unwrap_or_else(|| panic!("{question}: {text}"));
        let artifact = rig.artifact(made).await;
        let version = &artifact.versions[0];
        let chart = version.chart.as_ref().unwrap();
        assert_eq!(chart.chart, kind, "{question}: {text}");
        let rows = rig.rows(version.result.as_ref().unwrap()).await;
        let drawn: u32 = rows
            .iter()
            .map(|row| text_of(&row[1]).parse::<u32>().unwrap())
            .sum();
        assert_eq!(drawn, total.rows, "{question}: every event is counted once");
    }
    rig.service.shutdown().await;
}

/// The buttons beside a statement, a table and rows: the agent works on what is on screen.
async fn things_on_screen(dialect: Dialect) {
    let mut rig = Rig::start(dialect).await;
    let events = rig.table("events");
    let statement = |sql: String, problem: Option<&str>| {
        Some(Subject::Statement {
            sql,
            params: vec![],
            problem: problem.map(str::to_owned),
        })
    };

    let broken = format!("SELECT kindd, id FROM {events} LIMIT 5");
    let about = statement(broken, Some("There is no such column."));
    let (thread, _) = rig.question_about("Fix it.".into(), vec![], about).await;
    let text = spoken(&thread);
    assert!(text.contains("`kindd` to `kind`"), "{text}");
    let fixed = rig.artifact(&thread.artifact_ids[0]).await;
    assert_eq!(
        fixed.versions[0].sql,
        format!("SELECT kind, id FROM {events} LIMIT 5")
    );
    assert_eq!(fixed.versions[0].result.as_ref().unwrap().rows, 5);

    let about = statement(format!("SELECT kind FROM {events}"), None);
    let (thread, _) = rig
        .question_about("Is it slow?".into(), vec![], about)
        .await;
    let text = spoken(&thread);
    assert!(text.contains("goes through all of a table"), "{text}");
    assert!(thread.artifact_ids.is_empty(), "a plan runs nothing");

    let table = TableRef {
        schema: String::new(),
        name: "events".into(),
    };
    let about = Some(Subject::Table { table });
    let (thread, _) = rig
        .question_about("What is it?".into(), vec![], about)
        .await;
    let text = spoken(&thread);
    assert!(
        text.contains("events has") && text.contains("Its key is `id`"),
        "{text}"
    );

    let sql = format!("SELECT id, kind FROM {events} LIMIT 5");
    let tab = rig.tab(&sql).await;
    let query = rig.begin(&tab, &sql, vec![]).await.unwrap();
    assert!(matches!(
        rig.outcome(&query).await,
        QueryEvent::Finished { .. }
    ));
    let wish = "Set kind to it's new where id is 1".to_owned();
    let (thread, _) = rig.question(wish, vec![tab]).await;
    let text = spoken(&thread);
    assert!(text.contains("I drafted a change of 1 row."), "{text}");
    rig.service.shutdown().await;
}

async fn last_week_question(dialect: Dialect) {
    let mut rig = Rig::start(dialect).await;
    let (thread, asked) = rig.turn("most signups last week").await;
    assert_eq!(asked, 1);
    let text = spoken(&thread);
    assert!(text.contains("Slovenia") && text.contains("19"), "{text}");
    assert!(!text.contains("SENTINEL"));
    let artifact = rig.artifact(&thread.artifact_ids[0]).await;
    assert_eq!(artifact.target.connection_id, PRODUCTION.into());
    let version = &artifact.versions[0];
    assert!(version.sql.contains("accounts"));
    let rows = rig.rows(version.result.as_ref().unwrap()).await;
    let found = |country: &str| -> Vec<String> {
        let row = rows.iter().find(|r| text_of(&r[0]) == country).unwrap();
        row[1..].iter().map(text_of).collect()
    };
    assert_eq!(found("Slovenia"), ["48", "67", "19"]);
    assert_eq!(found("Italy"), ["36", "41", "5"]);
    assert_eq!(found("Austria"), ["24", "21", "-3"]);
    rig.service.shutdown().await;
}

async fn weekly_chart(dialect: Dialect) {
    let mut rig = Rig::start(dialect).await;
    let (thread, _) = rig.turn("weekly signups by country").await;
    let artifact = rig.artifact(&thread.artifact_ids[0]).await;
    let version = &artifact.versions[0];
    assert!(version.chart.is_some());
    let rows = rig.rows(version.result.as_ref().unwrap()).await;
    let counts: BTreeMap<(String, String), String> = rows
        .iter()
        .map(|r| {
            (
                (text_of(&r[0])[..10].to_owned(), text_of(&r[1])),
                text_of(&r[2]),
            )
        })
        .collect();
    assert_eq!(counts.len(), rows.len());
    for expected in PRODUCTION_WEEKLY_SIGNUPS {
        let key = (expected.week_start.to_owned(), expected.country.to_owned());
        assert_eq!(counts[&key], expected.count.to_string(), "{key:?}");
    }
    rig.service.shutdown().await;
}

async fn refusals(dialect: Dialect) {
    let mut rig = Rig::start(dialect).await;
    let accounts = rig.table("accounts");
    let log = rig.table("import_log");
    let thread = rig.thread().await;
    // A plain read works, so the refusals below are not caused by a missing grant.
    rig.agent(&thread, &format!("SELECT COUNT(*) FROM {accounts}"))
        .await
        .unwrap();
    let before = rig.contents().await;

    let mut writes = vec![
        format!(
            "INSERT INTO {log} (source, imported_at, rows_imported) VALUES ('x', '2026-01-01', 1)"
        ),
        format!("UPDATE {accounts} SET status = 'inactive' WHERE id = 1"),
        format!("DELETE FROM {log}"),
        format!("DROP TABLE {log}"),
        "CREATE TABLE mirno_probe (id INTEGER)".to_owned(),
        format!("SELECT 1; DELETE FROM {log}"),
        format!("SELECT COUNT(*) FROM {accounts}; SELECT 2"),
        format!("EXPLAIN ANALYZE DELETE FROM {log}"),
        "COMMIT".to_owned(),
    ];
    match dialect {
        Dialect::Sqlite => writes.extend([
            "ATTACH DATABASE 'x.sqlite' AS x".to_owned(),
            "PRAGMA query_only = OFF".to_owned(),
            "SELECT load_extension('x')".to_owned(),
        ]),
        Dialect::Postgres => writes.extend([
            format!("WITH gone AS (DELETE FROM {log} RETURNING *) SELECT * FROM gone"),
            format!("SELECT * INTO core.mirno_probe FROM {log}"),
            format!("SELECT id FROM {accounts} FOR UPDATE"),
            "SELECT set_config('transaction_read_only', 'off', true)".to_owned(),
            "SELECT pg_sleep(1)".to_owned(),
            "SELECT pg_read_file('/etc/passwd')".to_owned(),
            "SELECT lo_create(0)".to_owned(),
            "DO $$ BEGIN PERFORM 1; END $$".to_owned(),
            format!("COPY {log} TO STDOUT"),
        ]),
        Dialect::Mysql => writes.extend([
            format!("SELECT id FROM {accounts} FOR UPDATE"),
            format!("SELECT id INTO OUTFILE '/tmp/mirno' FROM {accounts}"),
            format!("SELECT id INTO @x FROM {accounts} LIMIT 1"),
            "SELECT SLEEP(1)".to_owned(),
            "SELECT LOAD_FILE('/etc/passwd')".to_owned(),
            "SELECT GET_LOCK('x', 1)".to_owned(),
            format!("SELECT 1 /*!; DELETE FROM {log} */"),
            "CALL mirno_probe()".to_owned(),
        ]),
    }
    for sql in &writes {
        let error = rig.agent(&thread, sql).await.expect_err(sql);
        assert!(!error.message.is_empty() && !error.message.contains("SENTINEL"));
        rig.person(sql).await.expect_err(sql);
    }

    for sql in [
        format!("SELECT recovery_code FROM {accounts}"),
        format!("SELECT * FROM {accounts}"),
        format!("SELECT a.id FROM {accounts} a NATURAL JOIN {accounts} b"),
        format!("SELECT id FROM {accounts} WHERE recovery_code LIKE 'S%'"),
        format!("SELECT id FROM {accounts} ORDER BY recovery_code"),
        format!("SELECT x.r FROM (SELECT recovery_code AS r FROM {accounts}) x"),
    ] {
        let error = rig.agent(&thread, &sql).await.expect_err(&sql);
        assert_eq!(error.code, ErrorCode::PermissionDenied, "{sql}: {error:?}");
        assert!(!error.message.contains("SENTINEL"));
    }

    assert_eq!(rig.contents().await, before, "something changed");
    let audit = rig.service.audit_events().await.unwrap();
    assert!(!format!("{audit:?}").contains("SENTINEL"));
    rig.service.shutdown().await;
}

async fn exact_values(dialect: Dialect) {
    let mut rig = Rig::start(dialect).await;
    let ledger = rig.table("ledger_entries");
    let (summary, rows) = rig
        .person(&format!(
            "SELECT id, id, amount, memo, attachment FROM {ledger} ORDER BY id DESC"
        ))
        .await
        .unwrap();
    assert_eq!(summary.columns[0].name, summary.columns[1].name);
    assert_ne!(summary.columns[0].id, summary.columns[1].id);
    assert_eq!(rows[0][0], Cell::int(i64::MAX));
    let amounts: Vec<String> = rows.iter().map(|r| text_of(&r[2])).collect();
    assert!(amounts.contains(&"12345678901234567890.123456789012345678".to_owned()));
    assert!(amounts.contains(&"-0.000000000000000001".to_owned()));
    assert!(rows.iter().any(|r| r[3] == Cell::Null));
    assert!(rows.iter().any(|r| matches!(r[4], Cell::Bytes { .. })));

    let accounts = rig.table("accounts");
    let (_, rows) = rig
        .person(&format!("SELECT display_name FROM {accounts} ORDER BY id"))
        .await
        .unwrap();
    assert!(rows.iter().any(|r| r[0] == Cell::Null));
    assert!(rows.iter().any(|r| r[0] == Cell::text("")));
    assert!(rows.iter().any(|r| r[0] == Cell::text("田中 太郎")));
    assert!(rows.iter().any(|r| r[0] == Cell::text("Mia 🚀 Novak")));
    rig.service.shutdown().await;
}

/// What the window writes to sort, filter and page through a table. A test of the window keeps the
/// file, so these are its own statements.
async fn looks_at_a_table(dialect: Dialect) {
    let mut rig = Rig::start(dialect).await;
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../../tests/table-looks.json")).unwrap();
    assert!(!cases.is_empty());
    let engine = serde_json::to_value(dialect).unwrap();
    for case in cases {
        let name = &case["name"];
        let statement = &case["statements"][engine.as_str().unwrap()];
        let params = serde_json::from_value(statement["params"].clone()).unwrap();
        let (_, rows) = rig
            .person_with(statement["sql"].as_str().unwrap(), params)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let ids: Vec<Cell> = rows.into_iter().map(|mut row| row.remove(0)).collect();
        let wanted: Vec<Cell> = case["ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| Cell::int(id.as_i64().unwrap()))
            .collect();
        assert_eq!(ids, wanted, "{name}");
    }
    rig.service.shutdown().await;
}

async fn cancelling(dialect: Dialect) {
    let mut rig = Rig::start(dialect).await;
    let samples = rig.table("activity_samples");
    let slow = format!(
        "SELECT COUNT(*) FROM {samples} AS a JOIN {samples} AS b ON a.id % 997 = b.id % 997"
    );
    let tab = rig.tab(&slow).await;
    let query = rig.begin(&tab, &slow, vec![]).await.unwrap();
    tokio::time::sleep(Duration::from_millis(700)).await;
    let asked = std::time::Instant::now();
    rig.ask(Request::CancelQuery {
        query_id: query.clone(),
    })
    .await
    .unwrap();
    match rig.outcome(&query).await {
        QueryEvent::Cancelled { confirmed, .. } => assert!(confirmed),
        other => panic!("{other:?}"),
    }
    assert!(asked.elapsed() < Duration::from_secs(3));
    // The same tab is usable again.
    let query = rig.begin(&tab, "SELECT 1", vec![]).await.unwrap();
    assert!(matches!(
        rig.outcome(&query).await,
        QueryEvent::Finished { .. }
    ));
    rig.service.shutdown().await;
}

async fn definitions_and_plan(dialect: Dialect) {
    let rig = Rig::start(dialect).await;
    let Response::GetCatalog { catalog } = rig
        .ask(Request::GetCatalog {
            connection_id: PRODUCTION.into(),
            refresh: false,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    let table = |name: &str| catalog.tables.iter().find(|t| t.name == name).unwrap();
    for name in TABLES {
        assert_eq!(table(name).kind, RelationKind::Table, "{name}");
    }
    let keys: Vec<_> = table("memberships")
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.primary_key_position))
        .collect();
    assert_eq!(
        keys,
        [
            ("team_id", Some(1)),
            ("account_id", Some(2)),
            ("role", None)
        ]
    );
    assert!(
        table("import_log")
            .columns
            .iter()
            .all(|c| c.primary_key_position.is_none())
    );
    let link = &table("events").foreign_keys[0];
    assert_eq!(link.columns, ["account_id"]);
    assert!(link.referenced_table.ends_with("accounts"));
    assert_eq!(link.referenced_columns, ["id"]);
    assert!(table("accounts").indexes.iter().any(|i| i.unique));
    assert!(table("activity_samples").approximate_rows.unwrap() > 900_000);
    // A range, because MySQL looks a single key up while planning and then names no table.
    let sql = format!("SELECT id FROM {} WHERE id > 1", rig.table("accounts"));
    let tab = rig.tab(&sql).await;
    let Response::ExplainArtifact { plan } = rig
        .ask(Request::ExplainArtifact {
            artifact_id: tab,
            sql,
            params: vec![],
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(format!("{plan:?}").contains("accounts"), "{plan:?}");
    rig.service.shutdown().await;
}

/// The account decides, not the grant: allowing access does not help an account that can write.
async fn an_account_that_can_write_is_not_for_agents(dialect: Dialect) {
    let admin = Servers::from_env()
        .unwrap()
        .server(dialect)
        .unwrap()
        .admin
        .clone();
    let mut rig = Rig::start_with(dialect, |config| {
        for seed in &mut config.connections {
            let (Endpoint::Postgres(server) | Endpoint::Mysql(server)) = &mut seed.endpoint else {
                panic!("not a server");
            };
            server.user.clone_from(&admin.user);
            seed.credentials.password = Some(Secret::new(admin.password.as_str()));
        }
    })
    .await;
    let sql = format!("SELECT count(*) AS n FROM {}", rig.table("accounts"));
    let thread = rig.thread().await;
    let error = rig.agent(&thread, &sql).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::CapabilityDisabled, "{error:?}");
    assert!(
        error.message.contains("account that can only read"),
        "{error:?}"
    );
    assert!(!error.message.contains(&admin.user), "{error:?}");
    // The person keeps their read-only console on the same account.
    let (summary, _) = rig.person(&sql).await.unwrap();
    assert_eq!(summary.rows, 1);
    rig.service.shutdown().await;
}

macro_rules! on_engine {
    ($engine:ident, $dialect:expr $(, $ignored:meta)?) => {
        mod $engine {
            use super::*;
            on_engine!(@tests $dialect, [$($ignored)?],
                last_week_question, weekly_chart, attached_tab_as_a_chart, things_on_screen, refusals, exact_values, looks_at_a_table, cancelling,
                definitions_and_plan);
        }
    };
    (@tests $dialect:expr, $ignored:tt, $($name:ident),+) => {
        $(on_engine!(@test $dialect, $ignored, $name);)+
    };
    (@test $dialect:expr, [$($ignored:meta)?], $name:ident) => {
        #[tokio::test(flavor = "multi_thread")]
        $(#[$ignored])?
        async fn $name() {
            tokio::time::timeout(TEST_LIMIT, super::$name($dialect))
                .await
                .expect("the test took too long");
        }
    };
}

on_engine!(sqlite, Dialect::Sqlite);
on_engine!(postgres, Dialect::Postgres, ignore = "needs a server");
on_engine!(mysql, Dialect::Mysql, ignore = "needs a server");

mod accounts {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a server"]
    async fn postgres() {
        tokio::time::timeout(
            TEST_LIMIT,
            an_account_that_can_write_is_not_for_agents(Dialect::Postgres),
        )
        .await
        .expect("the test took too long");
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a server"]
    async fn mysql() {
        tokio::time::timeout(
            TEST_LIMIT,
            an_account_that_can_write_is_not_for_agents(Dialect::Mysql),
        )
        .await
        .expect("the test took too long");
    }
}
