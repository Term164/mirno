//! Several databases of one server: listing them, adding the picked ones, and what they share.

use crate::common::*;
use crate::support::*;
use mirno_contracts::*;
use mirno_core::{SecretKey, SecretKind, SecretStore, unseal};
use std::sync::{Arc, atomic::Ordering};

const KEY: &str = "db.test:5432";

struct Server {
    h: Harness,
    db: Arc<FakeDb>,
    project: ProjectId,
}

async fn server_with(names: &[&str]) -> Server {
    let h = Harness::build(None, |_| {}, true).await;
    let db = add_server(&h, KEY);
    *db.databases.lock().unwrap() = Some(names.iter().map(|&n| n.to_owned()).collect());
    let project = project(&h, "Mine").await;
    Server { h, db, project }
}

fn at(draft: &mut ConnectionDraft) -> &mut DraftServer {
    match &mut draft.endpoint {
        DraftEndpoint::Postgres { server } => server,
        other => panic!("{other:?}"),
    }
}

fn without_database(mut draft: ConnectionDraft) -> ConnectionDraft {
    at(&mut draft).database = " ".into();
    draft
}

impl Server {
    fn typed(&self) -> ConnectionDraft {
        let mut d = draft(&self.project, "Dumps");
        d.environment = Environment::ProductionDump;
        without_database(d)
    }

    async fn add(
        &self,
        source: DatabaseSource,
        names: &[&str],
    ) -> Result<(Vec<Connection>, Option<NotAdded>), ServiceError> {
        let databases = names.iter().map(|&n| n.to_owned()).collect();
        let request = SetupRequest::AddDatabases {
            source,
            databases,
            listed: self.db.databases.lock().unwrap().clone().unwrap(),
        };
        match call(&self.h, request).await? {
            SetupResponse::AddDatabases { added, failed } => Ok((added, failed)),
            other => panic!("{other:?}"),
        }
    }

    async fn add_new(&self, names: &[&str]) -> Vec<Connection> {
        let (added, failed) = self
            .add(Self::typed_source(self.typed()), names)
            .await
            .unwrap();
        assert_eq!(failed, None);
        added
    }

    fn typed_source(draft: ConnectionDraft) -> DatabaseSource {
        DatabaseSource::New {
            draft,
            secrets: password(SENTINEL),
            keep_secrets_for_session_only: false,
        }
    }

    fn password_of(&self, id: &ConnectionId) -> String {
        let key = SecretKey::new(id, SecretKind::Password);
        let sealed = self.h.secrets.get(&key).unwrap().expect("a password");
        unseal(&sealed).unwrap().1.expose().to_owned()
    }

    async fn resave(
        &self,
        base: &Connection,
        change: impl FnOnce(&mut DraftServer),
        secrets: DraftSecrets,
    ) -> Option<SameServer> {
        let mut d = edit(base, load(&self.h, &base.id).await.0);
        change(at(&mut d));
        let request = SetupRequest::SaveDraft {
            draft: d,
            secrets,
            accept_database: None,
            keep_secrets_for_session_only: false,
            create_accounts: false,
        };
        match call(&self.h, request).await.unwrap() {
            SetupResponse::SaveDraft { same_server, .. } => same_server,
            other => panic!("{other:?}"),
        }
    }
}

fn existing(connection: &Connection) -> DatabaseSource {
    DatabaseSource::Existing {
        connection_id: connection.id.clone(),
    }
}

fn names(connections: &[Connection]) -> Vec<&str> {
    connections.iter().map(|c| c.name.as_str()).collect()
}

#[tokio::test]
async fn a_check_without_a_database_only_lists_those_a_connection_can_have() {
    let s = server_with(&["crm", "pg_odd", "postgres", " padded", "shop"]).await;
    let report = check(&s.h, s.typed(), password(SENTINEL)).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
    let listed: Vec<String> = ["crm", "postgres", "shop"].map(str::to_owned).into();
    assert_eq!(report.databases, Some(listed));
    // Nothing is said about the database that was only a way in.
    assert_eq!(report.server, None);
    assert_eq!(report.tables, None);
    assert_eq!(report.identity, IdentityFinding::NotChecked);
    assert_eq!(report.identity_token, None);
    assert_eq!(report.agent_access, AgentAccess::NotChecked);
    assert_eq!(report.account_creation, AccountCreation::NotChecked);
}

#[tokio::test]
async fn a_check_of_one_database_offers_the_others_too() {
    let s = server_with(&["app", "shop"]).await;
    let report = check(&s.h, draft(&s.project, "App"), password(SENTINEL)).await;
    assert_eq!(report.databases, Some(vec!["app".into(), "shop".into()]));
    assert!(report.tables.is_some());
}

#[tokio::test]
async fn a_server_without_any_to_open_says_so() {
    let s = server_with(&[]).await;
    let report = check(&s.h, s.typed(), password(SENTINEL)).await;
    assert_eq!(report.outcome, CheckOutcome::Failed);
    let last = report.steps.last().unwrap();
    assert_eq!(last.step, CheckStepKind::Database);
    assert!(last.message.contains("cannot open any"), "{}", last.message);
}

#[tokio::test]
async fn a_login_that_cannot_open_the_first_database_is_asked_for_another() {
    let s = server_with(&["shop"]).await;
    let refused = mirno_drivers::DriverError::new(ErrorCode::ConnectionFailed, "Not allowed.")
        .in_category(mirno_drivers::FailureCategory::Database);
    s.h.connector
        .failures
        .lock()
        .unwrap()
        .insert(KEY.into(), refused);
    let report = check(&s.h, s.typed(), password(SENTINEL)).await;
    let last = report.steps.last().unwrap();
    assert!(
        last.message.contains("Enter the name of a database"),
        "{}",
        last.message
    );
}

#[tokio::test]
async fn a_connection_still_needs_a_database_to_be_saved() {
    let s = server_with(&["shop"]).await;
    let error = save(&s.h, s.typed(), password(SENTINEL)).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
}

#[tokio::test]
async fn each_picked_database_becomes_a_connection_of_its_own_under_one_server() {
    let s = server_with(&["crm", "shop"]).await;
    let added = s.add_new(&["crm", "shop"]).await;
    assert_eq!(names(&added), ["crm", "shop"]);
    assert_ne!(added[0].id, added[1].id);
    let server = added[0].server.clone().expect("a server");
    assert_eq!(server.name, "Dumps");
    assert_eq!(added[1].server, Some(server));
    for connection in &added {
        assert_eq!(connection.database, connection.name);
        assert_eq!(connection.environment, Environment::ProductionDump);
        assert_eq!(s.password_of(&connection.id), SENTINEL);
    }
    // Nothing connected, and nothing was asked outside the window.
    assert_eq!(s.db.connects.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_name_that_is_taken_gets_the_server_with_it() {
    let s = server_with(&["shop"]).await;
    save(&s.h, draft(&s.project, "Shop"), password(SENTINEL))
        .await
        .unwrap();
    assert_eq!(names(&s.add_new(&["shop"]).await), ["shop on Dumps"]);
}

#[tokio::test]
async fn a_pick_that_cannot_be_saved_leaves_nothing_behind() {
    let s = server_with(&["shop"]).await;
    let local = |reads| {
        let mut d = s.typed();
        d.environment = Environment::Local;
        d.agent_reads = reads;
        d
    };
    let mut mysql = s.typed();
    mysql.endpoint = DraftEndpoint::Mysql {
        server: server(HOST, 3306, "reader"),
    };
    for (draft, picked) in [
        (s.typed(), vec![]),
        (s.typed(), vec!["shop", "shop"]),
        (s.typed(), vec!["shop", "template1"]),
        (local(AgentReads::WithoutAsking), vec!["shop"]),
        (mysql, vec!["shop"]),
    ] {
        let error = s
            .add(Server::typed_source(draft), &picked)
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{picked:?}");
    }
    let shop = s.add_new(&["shop"]).await;
    assert_eq!(names(&shop), ["shop"], "the name was still free");
}

#[tokio::test]
async fn a_stored_connection_can_get_more_of_its_databases() {
    let s = server_with(&["app", "crm", "shop"]).await;
    let mut d = draft(&s.project, "Main");
    d.environment = Environment::Local;
    d.restricted_columns = vec![RestrictedColumn {
        table: "accounts".into(),
        column: "email".into(),
    }];
    at(&mut d).change_user = Some("writer".into());
    d.agent_reads = AgentReads::WithoutAsking;
    let (main, ..) = save(&s.h, d, password(SENTINEL)).await.unwrap();
    assert_eq!(main.server, None);

    let (added, _) = s.add(existing(&main), &["crm"]).await.unwrap();
    let (crm, _) = load(&s.h, &added[0].id).await;
    assert_eq!(crm.restricted_columns.len(), 1);
    assert_eq!(crm.agent_reads, AgentReads::Ask);
    assert_eq!(s.password_of(&added[0].id), SENTINEL);
    let DraftEndpoint::Postgres { server } = &crm.endpoint else {
        panic!()
    };
    assert_eq!(server.change_user, None);

    // The first one came under the server too, and its access did not end over it.
    let (more, _) = s.add(existing(&main), &["shop"]).await.unwrap();
    assert_eq!(more[0].server, added[0].server);
    assert_eq!(load(&s.h, &main.id).await.0.base_revision, Some(1));

    // What is there already is not added twice.
    for name in ["app", "crm"] {
        let error = s.add(existing(&main), &[name]).await.unwrap_err();
        assert!(error.message.contains("already"), "{}", error.message);
    }
}

#[tokio::test]
async fn an_account_made_for_one_database_is_not_used_for_others() {
    let s = server_with(&["app", "crm"]).await;
    let mut d = draft(&s.project, "Main");
    at(&mut d).user = "mirno_reader_1a2b3c4d".into();
    let (main, ..) = save(&s.h, d, password(SENTINEL)).await.unwrap();
    let error = s.add(existing(&main), &["crm"]).await.unwrap_err();
    assert!(
        error.message.contains("your own login"),
        "{}",
        error.message
    );
}

#[tokio::test]
async fn a_new_password_or_address_reaches_the_other_databases() {
    let s = server_with(&["crm", "shop", "wiki"]).await;
    let added = s.add_new(&["crm", "shop", "wiki"]).await;
    let same = s.resave(&added[0], |_| {}, password("next")).await.unwrap();
    assert_eq!(same.changed, ["shop", "wiki"]);
    assert_eq!(same.failed, Vec::<String>::new());
    for connection in &added {
        assert_eq!(s.password_of(&connection.id), "next");
    }

    // The same for another address. Each keeps its own database.
    add_server(&s.h, "new.test:5432");
    let address = |server: &mut DraftServer| server.host = "new.test".into();
    let current = |c: &Connection| Connection {
        revision: 2,
        ..c.clone()
    };
    let same = s
        .resave(&current(&added[1]), address, password("moved"))
        .await;
    assert_eq!(same.unwrap().changed, ["crm", "wiki"]);
    let (wiki, _) = load(&s.h, &added[2].id).await;
    assert_eq!(wiki.base_revision, Some(3));
    let DraftEndpoint::Postgres { server } = wiki.endpoint else {
        panic!()
    };
    assert_eq!(
        (server.host.as_str(), server.database.as_str()),
        ("new.test", "wiki")
    );
}

#[tokio::test]
async fn a_change_that_is_only_about_one_database_stays_there() {
    let s = server_with(&["crm", "shop"]).await;
    let added = s.add_new(&["crm", "shop"]).await;
    let same = s
        .resave(
            &added[0],
            |server| server.schema = Some("sales".into()),
            keep(),
        )
        .await;
    assert_eq!(same, None);
    assert_eq!(load(&s.h, &added[1].id).await.0.base_revision, Some(1));
}

#[tokio::test]
async fn servers_do_not_mix_even_at_one_address() {
    let s = server_with(&["crm", "shop"]).await;
    let first = s.add_new(&["crm"]).await;
    let mut other = s.typed();
    other.name = "Second".into();
    let (second, _) = s.add(Server::typed_source(other), &["shop"]).await.unwrap();
    assert_ne!(first[0].server, second[0].server);
    assert_eq!(s.resave(&first[0], |_| {}, password("next")).await, None);
    assert_eq!(s.password_of(&second[0].id), SENTINEL);
}

#[tokio::test]
async fn the_server_tells_what_is_gone_and_what_is_new() {
    let s = server_with(&["crm", "shop", "wiki"]).await;
    let added = s.add_new(&["crm", "shop"]).await;
    let connect = |c: &Connection| Request::Connect {
        connection_id: c.id.clone(),
    };
    let news = async || {
        let mut all = connections_of(&s.h, &s.project).await;
        all.sort_by(|a, b| a.name.cmp(&b.name));
        all.iter()
            .map(|c| (c.missing, c.new_on_server))
            .collect::<Vec<_>>()
    };
    s.h.req(connect(&added[0])).await.unwrap();
    // The one that was listed and not picked is no news.
    assert_eq!(news().await, [(false, 0), (false, 0)]);
    let list = |names: &[&str]| {
        *s.db.databases.lock().unwrap() = Some(names.iter().map(|&n| n.to_owned()).collect());
    };
    list(&["crm", "sales", "wiki"]);
    s.h.req(connect(&added[0])).await.unwrap();
    assert_eq!(news().await, [(false, 1), (true, 1)]);
    // The list in the setup window marks it, and from then on a person has seen it.
    let d = load(&s.h, &added[0].id).await.0;
    let report = check(&s.h, d.clone(), keep()).await;
    assert_eq!(report.new_databases, ["sales"]);
    assert_eq!(news().await, [(false, 0), (true, 0)]);
    assert!(check(&s.h, d, keep()).await.new_databases.is_empty());
    list(&["crm", "sales", "shop", "wiki"]);
    s.h.req(connect(&added[0])).await.unwrap();
    assert_eq!(news().await, [(false, 0), (false, 0)]);
}

#[tokio::test]
async fn new_copies_are_chosen_for_all_that_are_added_and_for_later_ones() {
    let s = server_with(&["crm", "shop"]).await;
    let mut d = s.typed();
    d.follows_replaced = true;
    let (added, _) = s.add(Server::typed_source(d), &["crm"]).await.unwrap();
    let (later, _) = s.add(existing(&added[0]), &["shop"]).await.unwrap();
    for c in added.iter().chain(&later) {
        assert!(load(&s.h, &c.id).await.0.follows_replaced, "{}", c.name);
    }
    // A new password reaches the other one and leaves the choice as it is.
    s.resave(&added[0], |_| {}, password("another")).await;
    assert!(load(&s.h, &later[0].id).await.0.follows_replaced);
}

impl Server {
    /// What the menu says about each connection, by name: gone, and how many are new.
    async fn news(&self) -> Vec<(bool, u32)> {
        let mut all = connections_of(&self.h, &self.project).await;
        all.sort_by(|a, b| a.name.cmp(&b.name));
        all.iter().map(|c| (c.missing, c.new_on_server)).collect()
    }

    fn lists(&self, names: Vec<String>) {
        *self.db.databases.lock().unwrap() = Some(names);
    }

    async fn connect(&self, connection: &Connection) {
        let connection_id = connection.id.clone();
        self.h
            .req(Request::Connect { connection_id })
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_database_that_cannot_be_picked_is_no_news() {
    let s = server_with(&["crm", "shop"]).await;
    let added = s.add_new(&["crm"]).await;
    s.lists(
        ["crm", "pg_odd", " padded", "shop"]
            .map(str::to_owned)
            .into(),
    );
    s.connect(&added[0]).await;
    assert_eq!(s.news().await, [(false, 0)]);
}

#[tokio::test]
async fn a_list_that_was_cut_says_nothing_about_what_is_gone() {
    let s = server_with(&["crm", "shop"]).await;
    let added = s.add_new(&["crm", "shop"]).await;
    // As long as a list can be, with one name that is left out of it afterwards.
    let mut cut: Vec<String> = (2..mirno_drivers::DATABASES_MAX)
        .map(|n| format!("a{n}"))
        .collect();
    cut.extend(["crm".to_owned(), "pg_odd".to_owned()]);
    assert_eq!(cut.len(), mirno_drivers::DATABASES_MAX);
    s.lists(cut);
    s.connect(&added[0]).await;
    assert!(s.news().await.iter().all(|(missing, _)| !missing));
    check(&s.h, load(&s.h, &added[0].id).await.0, keep()).await;
    assert!(s.news().await.iter().all(|(missing, _)| !missing));
}

#[tokio::test]
async fn a_login_that_sees_fewer_makes_no_news_of_what_was_seen_before() {
    let all = ["crm", "sales", "shop", "wiki"];
    let s = server_with(&all).await;
    let added = s.add_new(&["crm", "shop"]).await;
    let narrow = |server: &mut DraftServer| server.user = "narrow".into();
    s.resave(&added[1], narrow, password("another")).await;
    s.lists(vec!["shop".into()]);
    check(&s.h, load(&s.h, &added[1].id).await.0, keep()).await;
    s.lists(all.map(str::to_owned).into());
    s.connect(&added[0]).await;
    assert_eq!(s.news().await, [(false, 0), (false, 0)]);
}
