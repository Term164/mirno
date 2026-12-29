//! Setup against the running disposable PostgreSQL and MySQL servers: check, save and run a
//! query, the failures a person meets, and the access script run for real.
//!
//! These need `pnpm test:servers` and run with `cargo test -- --ignored`. They only connect to
//! the servers `MIRNO_SERVERS` describes. Accounts the script test creates are dropped at the end,
//! whether or not it passed. Nothing touches the credential store of this computer.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use mirno_bridge::server::FixtureConfirmation;
use mirno_contracts::*;
use mirno_core::{
    ClientSession, MemorySecrets, NoFileDialogs, NoWindows, ReviewSession, Service, ServiceConfig,
    SetupConfig, SetupSession, SystemClock,
};
use mirno_fixtures::{Login, Servers};
use tokio::sync::mpsc;

const DATABASE: &str = "lumen_production";
const MISSING_DATABASE: &str = "lumen_does_not_exist";
const PASSWORD_PLACEHOLDER: &str = "<REPLACE_WITH_A_STRONG_PASSWORD>";
const HOST_PLACEHOLDER: &str = "<CLIENT_HOST>";
const LIMIT: Duration = Duration::from_secs(60);

struct Rig {
    setup: SetupSession,
    review: ReviewSession,
    session: ClientSession,
    events: mpsc::Receiver<ServiceEvent>,
    servers: Servers,
    dialect: Dialect,
    project: ProjectId,
    _data: tempfile::TempDir,
}

impl Rig {
    async fn start(dialect: Dialect) -> Self {
        let data = tempfile::tempdir().unwrap();
        let config = ServiceConfig {
            data_dir: data.path().to_path_buf(),
            app_version: "test".into(),
            clock: Arc::new(SystemClock),
            agent_clock: Arc::new(SystemClock),
            projects: vec![],
            connections: vec![],
            providers: vec![],
            confirmation: Arc::new(FixtureConfirmation::new(true)),
            help: Arc::new(mirno_core::NoHelpHost),
            setup: SetupConfig::new(
                Arc::new(MemorySecrets::new()),
                Arc::new(NoWindows),
                Arc::new(NoFileDialogs),
            ),
            gateway: Arc::new(mirno_core::Gateway::closed("No link in this test.")),
        };
        let service = Service::start(config).await.unwrap();
        let setup = service.open_setup_session();
        let review = service.open_review_session();
        let (session, events) = service.open_session();
        let mut rig = Self {
            setup,
            review,
            session,
            events,
            servers: Servers::from_env().unwrap(),
            dialect,
            project: "prj_unset".into(),
            _data: data,
        };
        let SetupResponse::CreateProject { project } = rig
            .call(SetupRequest::CreateProject {
                name: "Servers".into(),
            })
            .await
            .unwrap()
        else {
            panic!()
        };
        rig.project = project.id;
        rig
    }

    fn server(&self) -> &mirno_fixtures::FixtureServer {
        self.servers.server(self.dialect).unwrap()
    }

    fn reader(&self) -> Login {
        self.server().readers[DATABASE].clone()
    }

    async fn call(&self, request: SetupRequest) -> Result<SetupResponse, ServiceError> {
        let answer = tokio::time::timeout(
            LIMIT,
            self.setup.handle(SetupRequestEnvelope {
                protocol: PROTOCOL_VERSION,
                request_id: "servers".into(),
                request,
            }),
        )
        .await
        .unwrap();
        match answer.outcome {
            SetupOutcome::Ok { response } => Ok(*response),
            SetupOutcome::Error { error } => Err(error),
        }
    }

    fn server_draft(
        &self,
        host: &str,
        port: u16,
        database: &str,
        user: &str,
        ca: &std::path::Path,
    ) -> DraftServer {
        DraftServer {
            host: host.into(),
            port,
            database: database.into(),
            schema: (self.dialect == Dialect::Postgres).then(|| "core".into()),
            user: user.into(),
            change_user: None,
            tls: DraftTls::Verify {
                ca_file: Some(ca.to_string_lossy().into_owned()),
            },
            ssh: None,
        }
    }

    fn draft(&self, name: &str, server: DraftServer) -> ConnectionDraft {
        ConnectionDraft {
            connection_id: None,
            project_id: Some(self.project.clone()),
            base_revision: None,
            name: name.into(),
            environment: Environment::Sandbox,
            endpoint: match self.dialect {
                Dialect::Mysql => DraftEndpoint::Mysql { server },
                _ => DraftEndpoint::Postgres { server },
            },
            agent_reads: AgentReads::Ask,
            restricted_columns: vec![],
            follows_replaced: false,
        }
    }

    fn reader_draft(&self, name: &str) -> ConnectionDraft {
        let server = self.server();
        self.draft(
            name,
            self.server_draft(
                &server.host,
                server.port,
                DATABASE,
                &self.reader().user,
                &self.servers.ca_file,
            ),
        )
    }

    async fn check(&self, draft: ConnectionDraft, password: &str) -> CheckReport {
        self.check_with(draft, logs_in(password)).await
    }

    async fn check_with(&self, draft: ConnectionDraft, secrets: DraftSecrets) -> CheckReport {
        match self
            .call(SetupRequest::CheckDraft { draft, secrets })
            .await
            .unwrap()
        {
            SetupResponse::CheckDraft { report } => report,
            other => panic!("{other:?}"),
        }
    }

    async fn save(&self, draft: ConnectionDraft, password: &str) -> Connection {
        self.save_with(draft, logs_in(password)).await
    }

    async fn save_with(&self, draft: ConnectionDraft, secrets: DraftSecrets) -> Connection {
        match self
            .call(SetupRequest::SaveDraft {
                draft,
                secrets,
                accept_database: None,
                keep_secrets_for_session_only: false,
                create_accounts: false,
            })
            .await
            .unwrap()
        {
            SetupResponse::SaveDraft { connection, .. } => connection,
            other => panic!("{other:?}"),
        }
    }

    async fn ask(&self, request: Request) -> Result<Response, ServiceError> {
        let envelope = RequestEnvelope {
            protocol: PROTOCOL_VERSION,
            request_id: "servers".into(),
            request,
        };
        match self.session.handle(envelope).await.outcome {
            Outcome::Ok { response } => Ok(*response),
            Outcome::Error { error } => Err(error),
        }
    }

    async fn ask_review(&self, request: ReviewRequest) -> ReviewResponse {
        let envelope = ReviewRequestEnvelope {
            protocol: PROTOCOL_VERSION,
            request_id: "servers".into(),
            request,
        };
        match self.review.handle(envelope).await.outcome {
            ReviewOutcome::Ok { response } => *response,
            ReviewOutcome::Error { error } => panic!("{error:?}"),
        }
    }

    async fn draft_change(&self, connection: &Connection, sql: &str) -> Proposal {
        let drafted = self
            .ask(Request::DraftChange {
                connection_id: connection.id.clone(),
                title: "Change one row".into(),
                sql: sql.into(),
            })
            .await
            .unwrap();
        let Response::DraftChange { proposal } = drafted else {
            panic!()
        };
        proposal
    }

    async fn preview(&self, proposal: &Proposal) -> Proposal {
        let request = ReviewRequest::Preview {
            proposal_id: proposal.id.clone(),
        };
        let ReviewResponse::Preview { subject } = self.ask_review(request).await else {
            panic!()
        };
        subject.proposal
    }

    /// Reviews a proposal, approves it and returns the receipt.
    async fn apply(&self, proposal: &Proposal) -> Receipt {
        let state = self.preview(proposal).await.state;
        let ProposalState::Previewed { preview_id, .. } = state else {
            panic!("{state:?}")
        };
        let request = ReviewRequest::AskApproval {
            proposal_id: proposal.id.clone(),
            preview_id,
        };
        let ReviewResponse::AskApproval { subject, approved } = self.ask_review(request).await
        else {
            panic!()
        };
        assert!(approved);
        subject
            .receipt
            .unwrap_or_else(|| panic!("{:?}", subject.proposal.state))
    }

    /// Runs one query as the person and returns the row count, or the error it failed with.
    async fn run(&mut self, connection: &ConnectionId, sql: &str) -> Result<u64, ServiceError> {
        Ok(u64::from(self.read(connection, sql).await?.rows))
    }

    /// As [`Self::run`], and returns the whole summary.
    async fn read(
        &mut self,
        connection: &ConnectionId,
        sql: &str,
    ) -> Result<ResultSummary, ServiceError> {
        let Response::CreateArtifact { artifact } = self
            .ask(Request::CreateArtifact {
                connection_id: connection.clone(),
                thread_id: None,
                title: "T".into(),
                sql: sql.into(),
                params: vec![],
            })
            .await?
        else {
            panic!()
        };
        let Response::RunArtifact { query_id, .. } = self
            .ask(Request::RunArtifact {
                artifact_id: artifact.id,
                sql: sql.into(),
                params: vec![],
            })
            .await?
        else {
            panic!()
        };
        let finished = async {
            loop {
                let ServiceEvent::Query { event } = self.events.recv().await.unwrap() else {
                    continue;
                };
                match event {
                    QueryEvent::Batch {
                        query_id: id,
                        sequence,
                        ..
                    } if id == query_id => {
                        let _ = self
                            .ask(Request::AcknowledgeBatch {
                                query_id: id,
                                sequence,
                            })
                            .await;
                    }
                    QueryEvent::Finished {
                        query_id: id,
                        summary,
                        ..
                    } if id == query_id => {
                        return Ok(summary);
                    }
                    QueryEvent::Failed {
                        query_id: id,
                        error,
                    } if id == query_id => return Err(error),
                    QueryEvent::Cancelled { query_id: id, .. } if id == query_id => {
                        return Err(ServiceError::new(ErrorCode::Cancelled, "cancelled"));
                    }
                    _ => {}
                }
            }
        };
        tokio::time::timeout(LIMIT, finished).await.unwrap()
    }
}

/// The secrets of a connection that only reads.
fn logs_in(password: &str) -> DraftSecrets {
    DraftSecrets {
        password: SecretChange::Set {
            value: SecretText::new(password),
        },
        change_password: SecretChange::Keep,
        ssh_passphrase: SecretChange::Keep,
    }
}

fn step(report: &CheckReport, kind: CheckStepKind) -> &CheckStep {
    report
        .steps
        .iter()
        .find(|s| s.step == kind)
        .unwrap_or_else(|| panic!("no {kind:?} step in {:?}", report.steps))
}

fn unused_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn setup_flow(dialect: Dialect) {
    let mut rig = Rig::start(dialect).await;
    let server = rig.server().clone();
    let reader = rig.reader();
    let ca = rig.servers.ca_file.clone();

    // A verified reader: connected, agents allowed, the identity will be learned.
    let report = rig
        .check(rig.reader_draft("Reader"), &reader.password)
        .await;
    assert_eq!(
        report.outcome,
        CheckOutcome::Connected,
        "{:?}",
        report.steps
    );
    assert_eq!(
        report.agent_access,
        AgentAccess::Allowed,
        "{:?}",
        report.steps
    );
    assert_eq!(report.identity, IdentityFinding::WillBeLearned);
    assert!(report.server.is_some());
    let connection = rig.save(rig.reader_draft("Reader"), &reader.password).await;
    assert_eq!(connection.revision, 1);
    let rows = rig
        .run(
            &connection.id,
            "select id from accounts order by id limit 3",
        )
        .await
        .unwrap();
    assert_eq!(rows, 3);

    // The administrator connects, but agents are refused and the report says why.
    let admin_draft = rig.draft(
        "Admin",
        rig.server_draft(&server.host, server.port, DATABASE, &server.admin.user, &ca),
    );
    let report = rig.check(admin_draft.clone(), &server.admin.password).await;
    assert_eq!(
        report.outcome,
        CheckOutcome::Connected,
        "{:?}",
        report.steps
    );
    match &report.agent_access {
        AgentAccess::Refused { reasons } => assert!(!reasons.is_empty()),
        other => panic!("{other:?}"),
    }
    // A person can still read with it, and still cannot write.
    let connection = rig.save(admin_draft, &server.admin.password).await;
    let read = "select id from accounts order by id limit 3";
    assert_eq!(rig.run(&connection.id, read).await.unwrap(), 3);
    let write = "update accounts set status = status where id = 104";
    assert!(rig.run(&connection.id, write).await.is_err());

    // A wrong password is a login problem.
    let report = rig
        .check(rig.reader_draft("Wrong"), "not-the-password")
        .await;
    assert_eq!(report.outcome, CheckOutcome::Failed);
    assert_eq!(
        step(&report, CheckStepKind::Login).status,
        StepStatus::Failed
    );

    // A certificate authority that did not sign the server's certificate is a TLS problem.
    let wrong_ca = rig.draft(
        "Wrong CA",
        rig.server_draft(
            &server.host,
            server.port,
            DATABASE,
            &reader.user,
            &rig.servers.other_ca_file,
        ),
    );
    let report = rig.check(wrong_ca, &reader.password).await;
    assert_eq!(report.outcome, CheckOutcome::Failed);
    assert_eq!(step(&report, CheckStepKind::Tls).status, StepStatus::Failed);

    // A database that does not exist.
    let missing = rig.draft(
        "Missing",
        rig.server_draft(
            &server.host,
            server.port,
            MISSING_DATABASE,
            &reader.user,
            &ca,
        ),
    );
    let report = rig.check(missing, &reader.password).await;
    assert_eq!(report.outcome, CheckOutcome::Failed);
    let failed = report.steps.last().unwrap();
    assert_eq!(failed.status, StepStatus::Failed);
    assert!(
        matches!(failed.step, CheckStepKind::Database | CheckStepKind::Login),
        "{failed:?}"
    );

    // A port nobody listens on.
    let stopped = rig.draft(
        "Stopped",
        rig.server_draft(&server.host, unused_port(), DATABASE, &reader.user, &ca),
    );
    let report = rig.check(stopped, &reader.password).await;
    assert_eq!(report.outcome, CheckOutcome::Failed);
    assert_eq!(
        step(&report, CheckStepKind::Connect).status,
        StepStatus::Failed
    );
}

#[tokio::test]
#[ignore = "needs a server"]
async fn postgres_check_save_and_run() {
    setup_flow(Dialect::Postgres).await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn mysql_check_save_and_run() {
    setup_flow(Dialect::Mysql).await;
}

// ---------- the access script, run for real ----------

/// What the test needs from an administrator connection, per engine.
enum Admin {
    Postgres(tokio_postgres::Client),
    Mysql(mysql_async::Conn),
}

impl Admin {
    async fn connect(servers: &Servers, dialect: Dialect) -> Self {
        let server = servers.server(dialect).unwrap();
        if dialect == Dialect::Postgres {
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
            Self::Postgres(client)
        } else {
            let tls = mysql_async::SslOpts::default()
                .with_root_certs(vec![servers.ca_file.clone().into()])
                .with_disable_built_in_roots(true);
            let options = mysql_async::OptsBuilder::default()
                .ip_or_hostname(server.host.clone())
                .tcp_port(server.port)
                .user(Some(server.admin.user.clone()))
                .pass(Some(server.admin.password.clone()))
                .db_name(Some(DATABASE))
                .prefer_socket(false)
                .ssl_opts(tls);
            Self::Mysql(mysql_async::Conn::new(options).await.unwrap())
        }
    }

    /// Whether an account with this name exists on the server.
    async fn has_account(&mut self, name: &str) -> bool {
        match self {
            Self::Postgres(client) => !client
                .query("SELECT 1 FROM pg_roles WHERE rolname = $1", &[&name])
                .await
                .unwrap()
                .is_empty(),
            Self::Mysql(conn) => {
                use mysql_async::prelude::Queryable;
                let found: Option<u8> = conn
                    .exec_first("SELECT 1 FROM mysql.user WHERE User = ?", (name,))
                    .await
                    .unwrap();
                found.is_some()
            }
        }
    }

    async fn execute(&mut self, sql: &str) -> Result<(), String> {
        match self {
            Self::Postgres(client) => client.batch_execute(sql).await.map_err(|e| e.to_string()),
            Self::Mysql(conn) => {
                use mysql_async::prelude::Queryable;
                conn.query_drop(sql).await.map_err(|e| e.to_string())
            }
        }
    }
}

/// A password made for this run only.
fn generated_password() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn account_name() -> String {
    format!(
        "mirno_t_{}",
        &uuid::Uuid::new_v4().simple().to_string()[..12]
    )
}

fn script_of(script: &AccessScript) -> String {
    match script {
        AccessScript::Script { sql, .. } => sql.clone(),
        other => panic!("{other:?}"),
    }
}

/// Held while rights change. PostgreSQL refuses two grants on one table at the same time, and the
/// tests of this file share their tables.
static RIGHTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Held while the row of [`row`] changes. Several tests change it and put it back.
static ROW: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Runs a script the way an administrator would, for an account with another name.
async fn run_script(
    admin: &mut Admin,
    dialect: Dialect,
    script: &str,
    (planned, account): (&str, &str),
    password: &str,
) {
    assert!(script.contains(planned), "{script}");
    let _turn = RIGHTS.lock().await;
    for statement in filled(script, dialect, password)
        .replace(planned, account)
        .lines()
        .filter(|l| !l.trim().is_empty())
    {
        admin
            .execute(statement)
            .await
            .unwrap_or_else(|e| panic!("{statement}: {e}"));
    }
}

/// Fills in the two placeholders the way a database administrator would.
fn filled(script: &str, dialect: Dialect, password: &str) -> String {
    let literal = format!("'{password}'");
    let host = "'%'";
    let text = script.replace(PASSWORD_PLACEHOLDER, &literal);
    if dialect == Dialect::Mysql {
        text.replace(HOST_PLACEHOLDER, host)
    } else {
        text
    }
}

async fn drop_account(admin: &mut Admin, dialect: Dialect, name: &str) {
    let _turn = RIGHTS.lock().await;
    let result = if dialect == Dialect::Postgres {
        admin
            .execute(&format!(
                "DROP OWNED BY \"{name}\"; DROP ROLE IF EXISTS \"{name}\";"
            ))
            .await
    } else {
        admin
            .execute(&format!("DROP USER IF EXISTS '{name}'@'%'"))
            .await
    };
    if let Err(error) = result
        && !error.contains("does not exist")
    {
        panic!("the test account {name} could not be dropped: {error}");
    }
}

async fn script_flow(dialect: Dialect) {
    let mut rig = Rig::start(dialect).await;
    let servers = Servers::from_env().unwrap();
    let server = servers.server(dialect).unwrap().clone();
    let mut admin = Admin::connect(&servers, dialect).await;
    // A first account that can read the table list, so the check can build column grants. It stays:
    // the script has to work next to it.
    let name = account_name();
    // The script names its account from the settings. The server is shared, so this run renames it.
    let reader = account_name();
    let bootstrap = generated_password();
    let table = if dialect == Dialect::Postgres {
        "core.accounts"
    } else {
        "accounts"
    };
    let create = if dialect == Dialect::Postgres {
        format!(
            "CREATE ROLE \"{name}\" LOGIN PASSWORD '{bootstrap}'; GRANT CONNECT ON DATABASE {DATABASE} TO \"{name}\"; \
             GRANT USAGE ON SCHEMA core TO \"{name}\"; GRANT SELECT ON ALL TABLES IN SCHEMA core TO \"{name}\";"
        )
    } else {
        format!("CREATE USER '{name}'@'%' IDENTIFIED BY '{bootstrap}'")
    };
    let outcome = std::panic::AssertUnwindSafe(async {
        let turn = RIGHTS.lock().await;
        admin.execute(&create).await.unwrap();
        if dialect == Dialect::Mysql {
            admin
                .execute(&format!("GRANT SELECT ON {DATABASE}.* TO '{name}'@'%'"))
                .await
                .unwrap();
        }
        drop(turn);
        let mut draft = rig.draft(
            "Script",
            rig.server_draft(&server.host, server.port, DATABASE, &name, &servers.ca_file),
        );
        draft.restricted_columns = vec![RestrictedColumn {
            table: "accounts".into(),
            column: "recovery_code".into(),
        }];
        let report = rig.check(draft.clone(), &bootstrap).await;
        assert_eq!(
            report.outcome,
            CheckOutcome::Connected,
            "{:?}",
            report.steps
        );
        let script = script_of(&report.access_script);
        assert!(!script.contains("recovery_code"), "{script}");

        assert!(!script.contains(&name), "{script}");
        let password = generated_password();
        let planned = &mirno_contracts::defaults().setup.script_user;
        run_script(&mut admin, dialect, &script, (planned, &reader), &password).await;

        // Mirno accepts it as a verified reader.
        let mut draft = rig.draft(
            "Script",
            rig.server_draft(
                &server.host,
                server.port,
                DATABASE,
                &reader,
                &servers.ca_file,
            ),
        );
        draft.restricted_columns = vec![RestrictedColumn {
            table: "accounts".into(),
            column: "recovery_code".into(),
        }];
        let report = rig.check(draft.clone(), &password).await;
        assert_eq!(
            report.outcome,
            CheckOutcome::Connected,
            "{:?}",
            report.steps
        );
        assert_eq!(
            report.agent_access,
            AgentAccess::Allowed,
            "{:?}",
            report.steps
        );
        let connection = rig.save(draft, &password).await;
        let rows = rig
            .run(
                &connection.id,
                "select id from accounts order by id limit 2",
            )
            .await
            .unwrap();
        assert_eq!(rows, 2);
        // Mirno refuses a query that names the column, and the engine would refuse it too.
        let refused = rig
            .run(&connection.id, "select recovery_code from accounts limit 1")
            .await
            .unwrap_err();
        assert!(
            matches!(
                refused.code,
                ErrorCode::PermissionDenied | ErrorCode::SqlNotReadOnly | ErrorCode::DatabaseError
            ),
            "{refused:?}"
        );
        let direct = reader_error(dialect, &servers, &reader, &password, table).await;
        assert!(
            direct.contains("denied") || direct.contains("permission"),
            "the engine allowed the column: {direct}"
        );
    })
    .catch_unwind()
    .await;
    // The accounts go, whether or not an assertion above failed.
    for account in [&name, &reader] {
        if admin.has_account(account).await {
            drop_account(&mut admin, dialect, account).await;
        }
        assert!(
            !admin.has_account(account).await,
            "the test account was left behind"
        );
    }
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

/// What the engine itself says when the new account reads the restricted column.
async fn reader_error(
    dialect: Dialect,
    servers: &Servers,
    user: &str,
    password: &str,
    table: &str,
) -> String {
    let server = servers.server(dialect).unwrap();
    let sql = format!("SELECT recovery_code FROM {table} LIMIT 1");
    if dialect == Dialect::Postgres {
        let (client, connection) = tokio_postgres::Config::new()
            .host(&server.host)
            .port(server.port)
            .user(user)
            .password(password)
            .dbname(DATABASE)
            .connect(tokio_postgres::NoTls)
            .await
            .unwrap();
        tokio::spawn(connection);
        client
            .query(&sql, &[])
            .await
            .err()
            .map(|e| {
                e.to_string() + &format!("{:?}", e.as_db_error().map(|d| d.message().to_owned()))
            })
            .unwrap_or_default()
    } else {
        use mysql_async::prelude::Queryable;
        let tls = mysql_async::SslOpts::default()
            .with_root_certs(vec![servers.ca_file.clone().into()])
            .with_disable_built_in_roots(true);
        let options = mysql_async::OptsBuilder::default()
            .ip_or_hostname(server.host.clone())
            .tcp_port(server.port)
            .user(Some(user.to_owned()))
            .pass(Some(password.to_owned()))
            .db_name(Some(DATABASE))
            .prefer_socket(false)
            .ssl_opts(tls);
        let mut conn = mysql_async::Conn::new(options).await.unwrap();
        conn.query_drop(&sql)
            .await
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default()
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn postgres_access_script_makes_a_verified_reader() {
    script_flow(Dialect::Postgres).await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn mysql_access_script_makes_a_verified_reader() {
    script_flow(Dialect::Mysql).await;
}

// ---------- the account for changes, made by its script and used for real ----------

const CHANGE_ACCOUNT: &str = "UPDATE accounts SET status = 'inactive' WHERE id = 104";
const CHANGE_ENTRY: &str =
    "UPDATE ledger_entries SET memo = 'Checked' WHERE id = 9223372036854775603";

/// MySQL does not change a table with a restricted column, which `accounts` is.
fn change(dialect: Dialect) -> &'static str {
    match dialect {
        Dialect::Mysql => CHANGE_ENTRY,
        _ => CHANGE_ACCOUNT,
    }
}

/// The row this test changes, read by the administrator.
async fn row(admin: &mut Admin) -> String {
    match admin {
        Admin::Postgres(client) => client
            .query_one("SELECT a::text FROM core.accounts a WHERE id = 104", &[])
            .await
            .unwrap()
            .get(0),
        Admin::Mysql(conn) => {
            use mysql_async::prelude::Queryable;
            let row: mysql_async::Row = conn
                .query_first("SELECT * FROM ledger_entries WHERE id = 9223372036854775603")
                .await
                .unwrap()
                .unwrap();
            format!("{:?}", row.unwrap())
        }
    }
}

const EDITED_TEXT: &str = "c:\\new 'port'\r\n''; -- \\' č 🌅";

/// Edits every kind of cell in a result and reviews what comes out. Text is read back by the
/// administrator, so nothing in between can hide a different one.
async fn edit_flow(rig: &mut Rig, admin: &mut Admin, connection: &Connection) {
    let dialect = connection.dialect;
    let before = row(admin).await;
    let (sql, edits) = match dialect {
        Dialect::Mysql => (
            "SELECT memo, amount, id FROM ledger_entries WHERE id = 9223372036854775603",
            [
                (0, EDITED_TEXT),
                (1, "-12345678901234567890.123456789012345678"),
            ]
            .as_slice(),
        ),
        _ => (
            "SELECT id, display_name, is_test, created_at, deleted_at FROM core.accounts \
             WHERE id = 104",
            [
                (1, EDITED_TEXT),
                (2, "true"),
                (3, "2026-12-23T09:00:00.25Z"),
                (4, "2026-12-23 10:00:00+01"),
            ]
            .as_slice(),
        ),
    };
    let result = rig.read(&connection.id, sql).await.unwrap();
    let edits = edits
        .iter()
        .map(|&(column, value): &(usize, &str)| CellEdit {
            row: 0,
            column_id: result.columns[column].id.clone(),
            value: Some(value.to_owned()),
        })
        .collect();
    let drafted = rig
        .ask(Request::DraftEdits {
            result_id: result.result_id,
            edits,
        })
        .await
        .unwrap();
    let Response::DraftEdits { proposal } = drafted else {
        panic!()
    };
    let receipt = rig.apply(&proposal).await;
    assert_eq!((receipt.state, receipt.rows), (ReceiptState::Committed, 1));
    let written = match admin {
        Admin::Postgres(client) => client
            .query_one(
                "SELECT display_name || '|' || is_test || '|' || (created_at AT TIME ZONE 'UTC')
                   || '|' || (deleted_at AT TIME ZONE 'UTC') FROM core.accounts WHERE id = 104",
                &[],
            )
            .await
            .unwrap()
            .get::<_, String>(0),
        Admin::Mysql(conn) => {
            use mysql_async::prelude::Queryable;
            conn.query_first(
                "SELECT concat(memo, '|', amount) FROM ledger_entries
                 WHERE id = 9223372036854775603",
            )
            .await
            .unwrap()
            .unwrap()
        }
    };
    let expected = match dialect {
        Dialect::Mysql => "-12345678901234567890.123456789012345678",
        _ => "true|2026-12-23 09:00:00.25|2026-12-23 09:00:00",
    };
    assert_eq!(written, format!("{EDITED_TEXT}|{expected}"));

    let reverted = rig
        .ask(Request::RevertReceipt {
            receipt_id: receipt.id,
        })
        .await
        .unwrap();
    let Response::RevertReceipt { proposal } = reverted else {
        panic!()
    };
    assert_eq!(rig.apply(&proposal).await.state, ReceiptState::Committed);
    assert_eq!(row(admin).await, before);
}

/// Walks from an event to its account and to the events of that. The account of Mirno has no right
/// to one column there, so a statement for all of them would be refused.
async fn follow_flow(rig: &mut Rig, connection: &Connection) {
    let schema = match connection.dialect {
        Dialect::Mysql => connection.database.clone(),
        _ => "core".to_owned(),
    };
    let named = |name: &str| TableRef {
        schema: schema.clone(),
        name: name.into(),
    };
    let from = connection.dialect;
    let events = if from == Dialect::Mysql {
        "events"
    } else {
        "core.events"
    };
    let sql = format!("SELECT kind, id, account_id FROM {events} ORDER BY id LIMIT 1");
    let read = rig.read(&connection.id, &sql).await.unwrap();
    let follow = async |result_id: &ResultId, link| {
        let request = Request::FollowRow {
            result_id: result_id.clone(),
            row: 0,
            link,
        };
        match rig.ask(request).await {
            Ok(Response::FollowRow { found }) => found,
            other => panic!("{other:?}"),
        }
    };
    let link = |side| RowLink {
        side,
        table: named("events"),
        columns: vec!["account_id".into()],
        points_at: named("accounts"),
    };
    let event = follow(&read.result_id, None).await;
    assert_eq!((event.rows.len(), event.more), (1, false));
    assert!(event.columns.iter().any(|column| column.name == "payload"));

    let account = follow(&event.result_id, Some(link(LinkSide::BelongsTo))).await;
    assert_eq!(
        (account.table.clone(), account.rows.len()),
        (named("accounts"), 1)
    );
    let columns: Vec<_> = account.columns.iter().map(|c| c.name.as_str()).collect();
    assert!(columns.contains(&"email") && !columns.contains(&"recovery_code"));

    let events = follow(&account.result_id, Some(link(LinkSide::PointsHere))).await;
    assert_eq!(events.table, named("events"));
    let own = &account.rows[0][columns.iter().position(|name| *name == "id").unwrap()];
    let held = events
        .columns
        .iter()
        .position(|c| c.name == "account_id")
        .unwrap();
    assert!(!events.rows.is_empty() && events.rows.iter().all(|row| row[held] == *own));
}

async fn change_flow(rig: &mut Rig, admin: &mut Admin, dialect: Dialect, writer: &str) {
    let reader = rig.reader();
    let planned = &mirno_contracts::defaults().setup.script_change_user;
    let mut draft = rig.reader_draft("Changes");
    draft.restricted_columns = vec![RestrictedColumn {
        table: "accounts".into(),
        column: "recovery_code".into(),
    }];
    let report = rig.check(draft.clone(), &reader.password).await;
    let script = script_of(&report.change_script);
    assert!(!script.contains("recovery_code"), "{script}");
    let password = generated_password();
    run_script(admin, dialect, &script, (planned, writer), &password).await;

    let (DraftEndpoint::Postgres { server } | DraftEndpoint::Mysql { server }) =
        &mut draft.endpoint
    else {
        panic!()
    };
    server.change_user = Some(writer.into());
    let secrets = |password: &str| DraftSecrets {
        change_password: SecretChange::Set {
            value: SecretText::new(password),
        },
        ..logs_in(&reader.password)
    };
    // A wrong password for changes is said, and reading goes on.
    let report = rig.check_with(draft.clone(), secrets("not-it")).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
    assert_eq!(
        step(&report, CheckStepKind::ChangeAccount).status,
        StepStatus::Warning
    );
    let report = rig.check_with(draft.clone(), secrets(&password)).await;
    let change_account = step(&report, CheckStepKind::ChangeAccount);
    assert_eq!(
        change_account.status,
        StepStatus::Passed,
        "{change_account:?}"
    );
    assert_eq!(report.agent_access, AgentAccess::Allowed);
    let connection = rig.save_with(draft, secrets(&password)).await;

    follow_flow(rig, &connection).await;
    let before = row(admin).await;
    if dialect == Dialect::Mysql {
        let refused = rig.draft_change(&connection, CHANGE_ACCOUNT).await;
        let ProposalState::Ineligible { reason, .. } = rig.preview(&refused).await.state else {
            panic!("a table with a restricted column was reviewed")
        };
        assert!(reason.contains("restricted column"), "{reason}");
        // The grid says so before anything is typed.
        let result = rig
            .read(&connection.id, "SELECT id, status FROM accounts LIMIT 1")
            .await
            .unwrap();
        let editing = rig
            .ask(Request::GetEditing {
                result_id: result.result_id,
            })
            .await
            .unwrap();
        let Response::GetEditing {
            editing: ResultEditing::ReadOnly { reason },
            rows_of,
        } = editing
        else {
            panic!("{editing:?}")
        };
        assert!(reason.contains("restricted column"), "{reason}");
        // Its rows can be followed all the same.
        assert_eq!(rows_of.unwrap().name, "accounts");
    }
    let proposal = rig.draft_change(&connection, change(dialect)).await;
    let receipt = rig.apply(&proposal).await;
    assert_eq!((receipt.state, receipt.rows), (ReceiptState::Committed, 1));
    let changed = row(admin).await;
    assert_ne!(changed, before);

    let reverted = rig
        .ask(Request::RevertReceipt {
            receipt_id: receipt.id,
        })
        .await
        .unwrap();
    let Response::RevertReceipt { proposal } = reverted else {
        panic!()
    };
    assert_eq!(rig.apply(&proposal).await.state, ReceiptState::Committed);
    assert_eq!(row(admin).await, before);
    edit_flow(rig, admin, &connection).await;
}

async fn change_script_flow(dialect: Dialect) {
    let _turn = ROW.lock().await;
    let mut rig = Rig::start(dialect).await;
    let mut admin = Admin::connect(&rig.servers, dialect).await;
    let writer = account_name();
    let original = row(&mut admin).await;
    // Only this login sees it, and it goes with the login.
    let keep = match dialect {
        Dialect::Mysql => {
            "CREATE TEMPORARY TABLE kept AS
             SELECT * FROM ledger_entries WHERE id = 9223372036854775603"
        }
        _ => "CREATE TEMPORARY TABLE kept AS SELECT * FROM core.accounts WHERE id = 104",
    };
    admin.execute(keep).await.unwrap();
    let outcome = std::panic::AssertUnwindSafe(change_flow(&mut rig, &mut admin, dialect, &writer))
        .catch_unwind()
        .await;
    let after = row(&mut admin).await;
    if admin.has_account(&writer).await {
        drop_account(&mut admin, dialect, &writer).await;
    }
    if let Err(panic) = outcome {
        // The row other tests read goes back as well.
        let undo = match dialect {
            Dialect::Mysql => {
                "UPDATE ledger_entries l JOIN kept k ON k.id = l.id
                 SET l.memo = k.memo, l.amount = k.amount"
            }
            _ => {
                "UPDATE core.accounts a SET status = k.status, display_name = k.display_name,
                   is_test = k.is_test, created_at = k.created_at, deleted_at = k.deleted_at
                 FROM kept k WHERE k.id = a.id"
            }
        };
        admin.execute(undo).await.unwrap();
        std::panic::resume_unwind(panic);
    }
    assert_eq!(after, original);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn postgres_change_script_makes_an_account_that_changes_and_reverts() {
    change_script_flow(Dialect::Postgres).await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn mysql_change_script_makes_an_account_that_changes_and_reverts() {
    change_script_flow(Dialect::Mysql).await;
}

// ---------- a test on a dump ----------

const DUMP_DATABASE: &str = "lumen_dump";

impl Rig {
    /// A connection to one of the fixture databases that can also be changed.
    async fn changeable(&self, name: &str, environment: Environment, database: &str) -> Connection {
        let fixture = self.server();
        let (reader, writer) = (&fixture.readers[database], &fixture.writers[database]);
        let ca = &self.servers.ca_file;
        let mut server = self.server_draft(&fixture.host, fixture.port, database, &reader.user, ca);
        server.change_user = Some(writer.user.clone());
        let draft = ConnectionDraft {
            environment,
            ..self.draft(name, server)
        };
        let secrets = DraftSecrets {
            change_password: SecretChange::Set {
                value: SecretText::new(writer.password.clone()),
            },
            ..logs_in(&reader.password)
        };
        self.save_with(draft, secrets).await
    }

    async fn test_on(&self, change: &Proposal, dump: &Connection) -> Proposal {
        let request = Request::TestOnDump {
            proposal_id: change.id.clone(),
            connection_id: dump.id.clone(),
        };
        match self.ask(request).await.unwrap() {
            Response::TestOnDump { proposal } => proposal,
            other => panic!("{other:?}"),
        }
    }

    async fn refusal(&self, proposal: &Proposal) -> String {
        match self.preview(proposal).await.state {
            ProposalState::Ineligible { reason } => reason,
            other => panic!("{other:?}"),
        }
    }
}

/// Both databases are on one server, which is where a test could reach the wrong one.
async fn dump_flow(dialect: Dialect) {
    let mut rig = Rig::start(dialect).await;
    let production = rig
        .changeable("Production", Environment::Production, DATABASE)
        .await;
    let dump = rig
        .changeable("Dump", Environment::ProductionDump, DUMP_DATABASE)
        .await;
    // Another row than the ones that other tests change in production.
    let (table, set, id) = match dialect {
        Dialect::Mysql => ("ledger_entries", "memo = 'Tested'", "9223372036854775620"),
        _ => ("accounts", "status = 'inactive'", "118"),
    };
    let sql = &format!("SELECT id FROM {table} WHERE id = {id} AND {set}");
    let update = |table: &str| format!("UPDATE {table} SET {set} WHERE id = {id}");
    let change = rig.draft_change(&production, &update(table)).await;
    let test = rig.test_on(&change, &dump).await;
    let receipt = rig.apply(&test).await;
    assert_eq!((receipt.state, receipt.rows), (ReceiptState::Committed, 1));
    assert_eq!(rig.run(&dump.id, sql).await.unwrap(), 1);
    assert_eq!(rig.run(&production.id, sql).await.unwrap(), 0);

    let request = ReviewRequest::Preview {
        proposal_id: change.id.clone(),
    };
    let ReviewResponse::Preview { subject } = rig.ask_review(request).await else {
        panic!()
    };
    assert_eq!(subject.tests[0].compared.unwrap().same, 1);
    let reverted = rig
        .ask(Request::RevertReceipt {
            receipt_id: receipt.id,
        })
        .await
        .unwrap();
    let Response::RevertReceipt { proposal } = reverted else {
        panic!()
    };
    rig.apply(&proposal).await;
    assert_eq!(rig.run(&dump.id, sql).await.unwrap(), 0);

    // A connection that says it is a dump and leads to production.
    let wrong = rig
        .changeable("Wrong", Environment::ProductionDump, DATABASE)
        .await;
    let test = rig.test_on(&change, &wrong).await;
    let reason = rig.refusal(&test).await;
    assert!(
        reason.contains("cannot tell Wrong and Production apart"),
        "{reason}"
    );
    if dialect == Dialect::Mysql {
        // MySQL reaches every database of the server by name.
        let named = rig
            .draft_change(&production, &update(&format!("{DATABASE}.{table}")))
            .await;
        let test = rig.test_on(&named, &dump).await;
        let reason = rig.refusal(&test).await;
        assert!(reason.contains("database of this connection"), "{reason}");
    }
    assert_eq!(rig.run(&production.id, sql).await.unwrap(), 0);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn postgres_a_test_changes_the_dump_and_not_production() {
    dump_flow(Dialect::Postgres).await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn mysql_a_test_changes_the_dump_and_not_production() {
    dump_flow(Dialect::Mysql).await;
}

// ---------- the accounts Mirno makes itself ----------

/// Adds the database with the administrator's login, the way a person does with one of their own.
async fn add_with_accounts(rig: &Rig, draft: ConnectionDraft) -> (Connection, CreatedAccounts) {
    let password = &rig.server().admin.password;
    let _turn = RIGHTS.lock().await;
    match rig
        .call(SetupRequest::SaveDraft {
            draft,
            secrets: logs_in(password),
            accept_database: None,
            keep_secrets_for_session_only: false,
            create_accounts: true,
        })
        .await
        .unwrap()
    {
        SetupResponse::SaveDraft {
            connection,
            accounts: Some(accounts),
            ..
        } => (connection, accounts),
        other => panic!("{other:?}"),
    }
}

async fn made_accounts_flow(rig: &mut Rig, admin: &mut Admin, made: &mut Vec<String>) {
    let dialect = rig.dialect;
    let server = rig.server().clone();
    let mut draft = rig.draft(
        "Own accounts",
        rig.server_draft(
            &server.host,
            server.port,
            DATABASE,
            &server.admin.user,
            &rig.servers.ca_file,
        ),
    );
    draft.environment = Environment::Local;
    draft.agent_reads = AgentReads::WithoutAsking;
    draft.restricted_columns = vec![RestrictedColumn {
        table: "accounts".into(),
        column: "recovery_code".into(),
    }];
    let report = rig.check(draft.clone(), &server.admin.password).await;
    assert_eq!(report.account_creation, AccountCreation::Possible);
    let (connection, first) = add_with_accounts(rig, draft).await;
    made.extend(
        [Some(first.reader.clone()), first.change.clone()]
            .into_iter()
            .flatten(),
    );
    assert_eq!(first.change_refused, None);

    // The connection works as it was saved: agents may use it, and changes can be made.
    let SetupResponse::LoadDraft { draft: saved, .. } = rig
        .call(SetupRequest::LoadDraft {
            project_id: None,
            connection_id: Some(connection.id.clone()),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    let keep = DraftSecrets {
        password: SecretChange::Keep,
        ..logs_in("")
    };
    let report = rig.check_with(saved.clone(), keep).await;
    assert_eq!(
        report.agent_access,
        AgentAccess::Allowed,
        "{:?}",
        report.steps
    );
    assert_eq!(
        step(&report, CheckStepKind::ChangeAccount).status,
        StepStatus::Passed
    );
    assert!(matches!(
        report.account_creation,
        AccountCreation::Impossible { .. }
    ));
    let read = "select id from accounts order by id limit 2";
    assert_eq!(rig.run(&connection.id, read).await.unwrap(), 2);
    let hidden = "select recovery_code from accounts limit 1";
    assert!(rig.run(&connection.id, hidden).await.is_err());
    let before = row(admin).await;
    let proposal = rig.draft_change(&connection, change(dialect)).await;
    let receipt = rig.apply(&proposal).await;
    assert_eq!((receipt.state, receipt.rows), (ReceiptState::Committed, 1));
    let Response::RevertReceipt { proposal } = rig
        .ask(Request::RevertReceipt {
            receipt_id: receipt.id,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(rig.apply(&proposal).await.state, ReceiptState::Committed);
    assert_eq!(row(admin).await, before);

    // Signing in once more makes new ones, and the first two go.
    let mut again = saved;
    let (DraftEndpoint::Postgres { server: place } | DraftEndpoint::Mysql { server: place }) =
        &mut again.endpoint
    else {
        panic!()
    };
    place.user.clone_from(&server.admin.user);
    let (connection, second) = add_with_accounts(rig, again).await;
    made.extend(
        [Some(second.reader.clone()), second.change.clone()]
            .into_iter()
            .flatten(),
    );
    assert_eq!(rig.run(&connection.id, read).await.unwrap(), 2);
    for gone in [Some(&first.reader), first.change.as_ref()]
        .into_iter()
        .flatten()
    {
        assert!(!admin.has_account(gone).await, "{gone} stayed");
    }
}

async fn made_accounts(dialect: Dialect) {
    let _turn = ROW.lock().await;
    let mut rig = Rig::start(dialect).await;
    let mut admin = Admin::connect(&rig.servers, dialect).await;
    let mut made = Vec::new();
    let outcome = std::panic::AssertUnwindSafe(made_accounts_flow(&mut rig, &mut admin, &mut made))
        .catch_unwind()
        .await;
    for account in &made {
        if admin.has_account(account).await {
            drop_account(&mut admin, dialect, account).await;
        }
    }
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn postgres_accounts_mirno_makes_work_at_once() {
    made_accounts(Dialect::Postgres).await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn mysql_accounts_mirno_makes_work_at_once() {
    made_accounts(Dialect::Mysql).await;
}

// ---------- a dump that is made again ----------

/// The daily job of somebody else: it drops the database and makes it again. A plain `DROP` fails
/// while anybody is connected, so this also shows that Mirno keeps no session open.
async fn make_again(admin: &mut Admin, name: &str, rows: u32) {
    let mut last = String::new();
    for _ in 0..40 {
        match admin
            .execute(&format!("DROP DATABASE IF EXISTS {name}"))
            .await
        {
            Ok(()) => {
                last.clear();
                break;
            }
            Err(error) => last = error,
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(last, "");
    admin
        .execute(&format!("CREATE DATABASE {name}"))
        .await
        .unwrap();
    let Admin::Postgres(_) = admin else { panic!() };
    let servers = Servers::from_env().unwrap();
    let server = servers.server(Dialect::Postgres).unwrap();
    let (client, connection) = tokio_postgres::Config::new()
        .host(&server.host)
        .port(server.port)
        .user(&server.admin.user)
        .password(&server.admin.password)
        .dbname(name)
        .connect(tokio_postgres::NoTls)
        .await
        .unwrap();
    let open = tokio::spawn(connection);
    client
        .batch_execute(&format!(
            "CREATE TABLE orders AS SELECT g AS id FROM generate_series(1, {rows}) g; GRANT SELECT ON orders TO PUBLIC"
        ))
        .await
        .unwrap();
    drop(client);
    open.await.unwrap().unwrap();
}

#[tokio::test]
#[ignore = "needs a server"]
async fn postgres_a_dump_that_is_made_again_goes_on_when_the_person_chose_it() {
    let mut rig = Rig::start(Dialect::Postgres).await;
    let mut admin = Admin::connect(&rig.servers, Dialect::Postgres).await;
    let name = format!("mirno_again_{}", std::process::id());
    make_again(&mut admin, &name, 2).await;
    let server = rig.server().clone();
    let reader = rig.reader();
    let mut draft = rig.draft(
        "Again",
        DraftServer {
            schema: None,
            ..rig.server_draft(
                &server.host,
                server.port,
                &name,
                &reader.user,
                &rig.servers.ca_file,
            )
        },
    );
    draft.environment = Environment::ProductionDump;
    draft.follows_replaced = true;
    let followed = rig.save(draft.clone(), &reader.password).await;
    let asks = ConnectionDraft {
        name: "Asks".into(),
        follows_replaced: false,
        ..draft
    };
    let sql = "SELECT id FROM orders";
    assert_eq!(rig.run(&followed.id, sql).await, Ok(2));
    make_again(&mut admin, &name, 5).await;
    assert_eq!(rig.run(&followed.id, sql).await, Ok(5));

    // The same without the choice stops, and says what happened.
    let asks = rig.save(asks, &reader.password).await;
    assert_eq!(rig.run(&asks.id, sql).await, Ok(5));
    let disconnect = Request::Disconnect {
        connection_id: asks.id.clone(),
    };
    rig.ask(disconnect).await.unwrap();
    make_again(&mut admin, &name, 7).await;
    let connect = Request::Connect {
        connection_id: asks.id.clone(),
    };
    let refused = match rig.ask(connect).await {
        Err(error) => error,
        Ok(_) => rig.run(&asks.id, sql).await.unwrap_err(),
    };
    assert_eq!(refused.code, ErrorCode::IdentityMismatch);
    assert!(refused.message.contains("created again"), "{refused:?}");
    assert_eq!(rig.run(&followed.id, sql).await, Ok(7));
    for id in [followed.id, asks.id] {
        let _ = rig.ask(Request::Disconnect { connection_id: id }).await;
    }
    admin
        .execute(&format!("DROP DATABASE {name} WITH (FORCE)"))
        .await
        .unwrap();
}
