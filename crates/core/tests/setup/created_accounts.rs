//! Accounts that Mirno makes on the server itself, so that agents can work on a connection at once.

use crate::common::*;
use crate::support::*;
use mirno_contracts::*;
use mirno_core::{SecretKey, SecretKind, SecretStore, unseal};
use mirno_drivers::{AccountGoal, AccountMaker, DriverError};
use std::sync::{Arc, atomic::Ordering};

const HERE: &str = "localhost";
const KEY: &str = "localhost:5432";

struct Shop {
    h: Harness,
    db: Arc<FakeDb>,
    project: ProjectId,
}

/// A server whose account `admin` can make others.
async fn shop() -> Shop {
    let h = Harness::build(None, |_| {}, true).await;
    let db = add_server(&h, KEY);
    let maker = AccountMaker {
        host: Some("172.17.%".into()),
    };
    h.connector
        .makers
        .lock()
        .unwrap()
        .insert("admin".into(), maker);
    let project = project(&h, "Mine").await;
    Shop { h, db, project }
}

fn hidden(table: &str, column: &str) -> RestrictedColumn {
    RestrictedColumn {
        table: table.into(),
        column: column.into(),
    }
}

impl Shop {
    fn draft(&self, environment: Environment) -> ConnectionDraft {
        let mut d = draft(&self.project, "Shop");
        d.environment = environment;
        d.endpoint = DraftEndpoint::Postgres {
            server: server(HERE, 5432, "admin"),
        };
        d
    }

    async fn add(
        &self,
        draft: ConnectionDraft,
        secrets: DraftSecrets,
    ) -> Result<(Connection, CreatedAccounts), ServiceError> {
        let request = SetupRequest::SaveDraft {
            draft,
            secrets,
            accept_database: None,
            keep_secrets_for_session_only: false,
            create_accounts: true,
        };
        match call(&self.h, request).await? {
            SetupResponse::SaveDraft {
                connection,
                accounts: Some(accounts),
                ..
            } => Ok((connection, accounts)),
            other => panic!("{other:?}"),
        }
    }

    /// The connection as the window shows it for editing, with the login that makes accounts typed
    /// over the one in use.
    async fn again(&self, base: &Connection) -> ConnectionDraft {
        let mut d = edit(base, load(&self.h, &base.id).await.0);
        if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
            server.user = "admin".into();
        }
        d
    }

    fn runs(&self) -> Vec<AccountRun> {
        self.h.connector.account_runs.lock().unwrap().clone()
    }

    fn stored(&self, id: &ConnectionId, kind: SecretKind) -> Option<String> {
        let sealed = self.h.secrets.get(&SecretKey::new(id, kind)).unwrap()?;
        Some(unseal(&sealed).unwrap().1.expose().to_owned())
    }

    /// Nothing was saved, and no account that was made is left.
    async fn assert_nothing_left(&self) {
        assert!(connections_of(&self.h, &self.project).await.is_empty());
        assert!(self.h.secrets.is_empty());
        let runs = self.runs();
        for made in runs.iter().filter(|run| run.sql[0].starts_with("CREATE")) {
            assert!(
                runs.iter()
                    .any(|run| run.account == made.account && drops(run)),
                "{} stayed",
                made.account
            );
        }
    }
}

fn drops(run: &AccountRun) -> bool {
    run.goal == AccountGoal::Gone
}

fn users(d: &ConnectionDraft) -> (String, Option<String>) {
    let (DraftEndpoint::Postgres { server } | DraftEndpoint::Mysql { server }) = &d.endpoint else {
        panic!()
    };
    (server.user.clone(), server.change_user.clone())
}

#[tokio::test]
async fn a_check_says_whether_the_login_can_make_accounts() {
    let shop = shop().await;
    let report = check(&shop.h, shop.draft(Environment::Local), password(SENTINEL)).await;
    assert_eq!(report.account_creation, AccountCreation::Possible);
    let mut other = shop.draft(Environment::Local);
    other.endpoint = DraftEndpoint::Postgres {
        server: server(HERE, 5432, "app"),
    };
    let report = check(&shop.h, other, password(SENTINEL)).await;
    let AccountCreation::Impossible { reason } = report.account_creation else {
        panic!("{:?}", report.account_creation)
    };
    assert!(reason.contains("cannot create accounts"), "{reason}");
    shop.h.connector.failures.lock().unwrap().insert(
        KEY.into(),
        DriverError::new(ErrorCode::ConnectionFailed, "Off."),
    );
    let report = check(&shop.h, shop.draft(Environment::Local), password(SENTINEL)).await;
    assert_eq!(report.account_creation, AccountCreation::NotChecked);
}

#[tokio::test]
async fn adding_a_local_database_makes_both_accounts_and_asks_nothing() {
    let shop = shop().await;
    shop.h.confirm.allow_changes.store(false, Ordering::SeqCst);
    let mut d = shop.draft(Environment::Local);
    d.agent_reads = AgentReads::WithoutAsking;
    d.restricted_columns = vec![hidden("accounts", "recovery_code")];
    let (connection, accounts) = shop.add(d, password(SENTINEL)).await.unwrap();

    let reader = accounts.reader;
    let change = accounts.change.unwrap();
    assert_eq!(accounts.change_refused, None);
    assert!(reader.starts_with("mirno_reader_"), "{reader}");
    assert!(change.starts_with("mirno_writer_"), "{change}");
    let (loaded, states) = load(&shop.h, &connection.id).await;
    assert_eq!(users(&loaded), (reader.clone(), Some(change.clone())));
    assert_eq!(states.password, SecretState::Stored);
    assert_eq!(states.change_password, SecretState::Stored);

    // The typed login made both and is not kept.
    let runs = shop.runs();
    let made: Vec<&str> = runs.iter().map(|run| run.account.as_str()).collect();
    assert_eq!(made, [&reader, &change]);
    for run in &runs {
        assert_eq!(run.user, "admin");
        assert_eq!(run.password.as_deref(), Some(SENTINEL));
        assert!(!run.sql.join("\n").contains(SENTINEL));
    }
    let read = shop.stored(&connection.id, SecretKind::Password).unwrap();
    let write = shop
        .stored(&connection.id, SecretKind::ChangePassword)
        .unwrap();
    assert_ne!(read, write);
    assert!(read != SENTINEL && write != SENTINEL && read.len() > 32);
    // PostgreSQL can write statements to its log, so the password itself is not in them.
    assert!(!runs[0].sql.join("\n").contains(&read));

    // The hidden column is out of reach on the server as well.
    let sql = runs[0].sql.join("\n");
    assert!(
        sql.contains(r#"GRANT SELECT ("id", "email", "country") ON TABLE "public"."accounts""#)
    );
    assert!(!sql.contains("recovery_code"), "{sql}");
    assert_eq!(
        runs[0].goal,
        AccountGoal::Reads(vec!["accounts".into(), "events".into()])
    );
    // Tables made later are readable without another account.
    assert!(sql.contains("ALTER DEFAULT PRIVILEGES"), "{sql}");
    assert!(shop.h.confirm.accounts.lock().unwrap().is_empty());
    assert!(shop.h.confirm.readings.lock().unwrap().is_empty());

    let audit = shop.h.service.audit_events().await.unwrap();
    assert!(
        audit
            .iter()
            .any(|event| event.outcome == "accounts_created")
    );
}

#[tokio::test]
async fn an_agent_can_work_there_at_once() {
    let shop = shop().await;
    let mut d = shop.draft(Environment::Local);
    d.agent_reads = AgentReads::WithoutAsking;
    let (connection, _) = shop.add(d, password(SENTINEL)).await.unwrap();
    let request = Request::CreateThread {
        project_id: shop.project.clone(),
        title: None,
    };
    let Response::CreateThread { thread } = shop.h.req(request).await.unwrap() else {
        panic!()
    };
    let host = shop.h.service.tool_host(shop.h.agent_actor(&thread.id));
    host.call(run_call(connection.id.as_str(), "select id from events"))
        .await
        .unwrap();
}

#[tokio::test]
async fn mysql_accounts_may_sign_in_from_where_the_login_does() {
    let shop = shop().await;
    let mut d = shop.draft(Environment::Local);
    d.endpoint = DraftEndpoint::Mysql {
        server: server(HERE, 5432, "admin"),
    };
    let tables: Vec<CatalogTable> = shop.db.catalog.lock().unwrap().clone();
    *shop.db.catalog.lock().unwrap() = tables
        .into_iter()
        .map(|t| CatalogTable {
            has_restricted_columns: false,
            schema: "app".into(),
            ..t
        })
        .collect();
    let (_, accounts) = shop.add(d, password(SENTINEL)).await.unwrap();
    let runs = shop.runs();
    let account = format!("'{}'@'172.17.%'", accounts.reader);
    assert!(
        runs[0].sql[0].starts_with(&format!("CREATE USER {account} IDENTIFIED BY '")),
        "{:?}",
        runs[0].sql
    );
    for sql in &runs[0].sql[1..] {
        assert!(sql.starts_with("GRANT SELECT ON "), "{sql}");
        assert!(sql.ends_with(&format!(" TO {account};")), "{sql}");
    }
}

#[tokio::test]
async fn no_account_is_made_where_production_rules_apply() {
    let shop = shop().await;
    for environment in [Environment::Production, Environment::Unclassified] {
        let error = shop
            .add(shop.draft(environment), password(SENTINEL))
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{environment:?}");
    }
    assert!(shop.runs().is_empty());
    shop.assert_nothing_left().await;
}

#[tokio::test]
async fn a_server_elsewhere_is_asked_about_once() {
    let shop = shop().await;
    add_server(&shop.h, "db.test:5432");
    let far = |reads| {
        let mut d = shop.draft(Environment::Local);
        d.agent_reads = reads;
        d.endpoint = DraftEndpoint::Postgres {
            server: server(HOST, 5432, "admin"),
        };
        d
    };
    shop.h.confirm.allow_changes.store(false, Ordering::SeqCst);
    let error = shop
        .add(far(AgentReads::Ask), password(SENTINEL))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(shop.runs().is_empty());
    {
        let asked = shop.h.confirm.accounts.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].endpoint_label, "db.test:5432");
        assert_eq!(asked[0].database, "app");
    }
    // One question covers both when agents may read without asking.
    shop.h.confirm.allow_changes.store(true, Ordering::SeqCst);
    shop.add(far(AgentReads::WithoutAsking), password(SENTINEL))
        .await
        .unwrap();
    assert_eq!(shop.h.confirm.accounts.lock().unwrap().len(), 1);
    let readings = shop.h.confirm.readings.lock().unwrap();
    assert_eq!(readings.len(), 1);
    assert!(readings[0].makes_accounts);
}

#[tokio::test]
async fn no_password_of_a_new_mysql_account_crosses_the_network_readable() {
    let shop = shop().await;
    let mut d = shop.draft(Environment::Local);
    let mut far = server("db.test", 3306, "admin");
    far.tls = DraftTls::Unencrypted;
    d.endpoint = DraftEndpoint::Mysql { server: far };
    let error = shop.add(d, password(SENTINEL)).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    assert!(error.message.contains("readable"), "{}", error.message);
    assert!(shop.runs().is_empty());
    assert!(shop.h.confirm.accounts.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_reader_agents_could_not_use_is_taken_away_again() {
    let shop = shop().await;
    *shop.db.safe_reads.lock().unwrap() =
        Capability::disabled("Every account can create objects in this schema.");
    let error = shop
        .add(shop.draft(Environment::Local), password(SENTINEL))
        .await
        .unwrap_err();
    assert!(
        error
            .message
            .contains("Every account can create objects in this schema."),
        "{}",
        error.message
    );
    assert!(error.message.contains("Nothing was saved"));
    assert_eq!(shop.runs().len(), 2);
    shop.assert_nothing_left().await;
}

#[tokio::test]
async fn a_server_that_refuses_the_reader_changes_nothing() {
    let shop = shop().await;
    *shop.h.connector.account_refusal.lock().unwrap() = Some((
        "mirno_reader".into(),
        DriverError::new(ErrorCode::PermissionDenied, "Not allowed here."),
    ));
    let error = shop
        .add(shop.draft(Environment::Local), password(SENTINEL))
        .await
        .unwrap_err();
    assert!(error.message.contains("Not allowed here."));
    shop.assert_nothing_left().await;
}

#[tokio::test]
async fn a_connection_works_without_the_account_for_changes() {
    let shop = shop().await;
    *shop.h.connector.change_refusal.lock().unwrap() = Some(DriverError::new(
        ErrorCode::CapabilityDisabled,
        "This server only allows reading.",
    ));
    let (connection, accounts) = shop
        .add(shop.draft(Environment::Local), password(SENTINEL))
        .await
        .unwrap();
    assert_eq!(accounts.change, None);
    assert_eq!(
        accounts.change_refused.as_deref(),
        Some("This server only allows reading.")
    );
    let (loaded, _) = load(&shop.h, &connection.id).await;
    assert_eq!(users(&loaded), (accounts.reader, None));
    let runs = shop.runs();
    assert_eq!(runs.len(), 3);
    assert!(runs[2].account.starts_with("mirno_writer_") && drops(&runs[2]));
}

#[tokio::test]
async fn an_account_for_changes_of_ones_own_stays() {
    let shop = shop().await;
    let mut d = shop.draft(Environment::Sandbox);
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.change_user = Some("editor".into());
    }
    let secrets = DraftSecrets {
        change_password: SecretChange::Set {
            value: SecretText::new("their own"),
        },
        ..password(SENTINEL)
    };
    let (connection, accounts) = shop.add(d, secrets).await.unwrap();
    assert_eq!((accounts.change, accounts.change_refused), (None, None));
    assert_eq!(shop.runs().len(), 1);
    let (loaded, _) = load(&shop.h, &connection.id).await;
    assert_eq!(users(&loaded).1.as_deref(), Some("editor"));
    assert_eq!(
        shop.stored(&connection.id, SecretKind::ChangePassword)
            .as_deref(),
        Some("their own")
    );
}

#[tokio::test]
async fn nothing_is_made_for_a_connection_that_could_not_be_saved() {
    let shop = shop().await;
    // A password nobody saw has to be kept, or the account is lost.
    shop.h.secrets.set_unavailable(true);
    let error = shop
        .add(shop.draft(Environment::Local), password(SENTINEL))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::SecureStorageUnavailable);
    shop.h.secrets.set_unavailable(false);
    let request = SetupRequest::SaveDraft {
        draft: shop.draft(Environment::Local),
        secrets: password(SENTINEL),
        accept_database: None,
        keep_secrets_for_session_only: true,
        create_accounts: true,
    };
    let error = call(&shop.h, request).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    // A login that may not, and a file.
    let mut ordinary = shop.draft(Environment::Local);
    ordinary.endpoint = DraftEndpoint::Postgres {
        server: server(HERE, 5432, "app"),
    };
    let error = shop.add(ordinary, password(SENTINEL)).await.unwrap_err();
    assert!(error.message.contains("cannot create accounts"));
    let mut file = shop.draft(Environment::Local);
    file.endpoint = DraftEndpoint::Sqlite {
        path: full_path("data/shop.sqlite"),
    };
    let error = shop.add(file, keep()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    assert!(shop.runs().is_empty());
    shop.assert_nothing_left().await;
}

#[tokio::test]
async fn new_accounts_replace_the_ones_mirno_made_before() {
    let shop = shop().await;
    let (first, before) = shop
        .add(shop.draft(Environment::Local), password(SENTINEL))
        .await
        .unwrap();
    let (second, after) = shop
        .add(shop.again(&first).await, password(SENTINEL))
        .await
        .unwrap();
    assert!(after.change.is_some());
    assert_ne!(before.reader, after.reader);
    let gone = |name: &str| {
        shop.runs()
            .iter()
            .any(|run| run.account == name && drops(run))
    };
    assert!(gone(&before.reader) && gone(&before.change.unwrap()));
    assert!(!gone(&after.reader));

    // One that another connection signs in with stays.
    let mut copy = shop.draft(Environment::Local);
    copy.name = "Copy".into();
    if let DraftEndpoint::Postgres { server } = &mut copy.endpoint {
        server.user.clone_from(&after.reader);
    }
    save(&shop.h, copy, password("known")).await.unwrap();
    shop.add(shop.again(&second).await, password(SENTINEL))
        .await
        .unwrap();
    assert!(!gone(&after.reader));
}

#[tokio::test]
async fn accounts_are_only_made_in_the_database_the_connection_knows() {
    let shop = shop().await;
    let (first, _) = shop
        .add(shop.draft(Environment::Local), password(SENTINEL))
        .await
        .unwrap();
    let request = Request::GetCatalog {
        connection_id: first.id.clone(),
        refresh: true,
    };
    shop.h.req(request).await.unwrap();
    *shop.db.fingerprint.lock().unwrap() = "another".into();
    let made = shop.runs().len();
    let error = shop
        .add(shop.again(&first).await, password(SENTINEL))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::IdentityMismatch);
    assert_eq!(shop.runs().len(), made);
}
