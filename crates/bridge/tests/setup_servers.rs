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
    ClientSession, MemorySecrets, NoSetupHost, Service, ServiceConfig, SetupConfig, SetupSession,
    SystemClock,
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
            setup: SetupConfig::new(Arc::new(MemorySecrets::new()), Arc::new(NoSetupHost)),
            gateway: Arc::new(mirno_core::Gateway::closed("No link in this test.")),
        };
        let service = Service::start(config).await.unwrap();
        let setup = service.open_setup_session();
        let (session, events) = service.open_session();
        let mut rig = Self {
            setup,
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
            restricted_columns: vec![],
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
        let secrets = DraftSecrets {
            password: SecretChange::Set {
                value: SecretText::new(password),
            },
            ssh_passphrase: SecretChange::Keep,
        };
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
        let secrets = DraftSecrets {
            password: SecretChange::Set {
                value: SecretText::new(password),
            },
            ssh_passphrase: SecretChange::Keep,
        };
        match self
            .call(SetupRequest::SaveDraft {
                draft,
                secrets,
                accept_database: None,
                keep_secrets_for_session_only: false,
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

    /// Runs one query as the person and returns the row count, or the error it failed with.
    async fn run(&mut self, connection: &ConnectionId, sql: &str) -> Result<u64, ServiceError> {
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
                        return Ok(u64::from(summary.rows));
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
    let report = rig.check(admin_draft, &server.admin.password).await;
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

fn script_of(report: &CheckReport) -> String {
    match &report.access_script {
        AccessScript::Script { sql, .. } => sql.clone(),
        other => panic!("{other:?} in {:?}", report.steps),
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
        admin.execute(&create).await.unwrap();
        if dialect == Dialect::Mysql {
            admin
                .execute(&format!("GRANT SELECT ON {DATABASE}.* TO '{name}'@'%'"))
                .await
                .unwrap();
        }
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
        let script = script_of(&report);
        assert!(!script.contains("recovery_code"), "{script}");

        assert!(!script.contains(&name), "{script}");
        let password = generated_password();
        let planned = &mirno_contracts::defaults().setup.script_user;
        assert!(script.contains(planned.as_str()), "{script}");
        for statement in filled(&script, dialect, &password)
            .replace(planned.as_str(), &reader)
            .lines()
            .filter(|l| !l.trim().is_empty())
        {
            admin
                .execute(statement)
                .await
                .unwrap_or_else(|e| panic!("{statement}: {e}"));
        }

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
