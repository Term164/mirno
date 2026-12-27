//! The scripts in `docs/accounts.md` are the ones Mirno writes. That such a script makes an account
//! the servers accept is shown on real ones, in `crates/bridge/tests/setup_servers.rs`.

use crate::common::*;
use crate::support::*;
use mirno_contracts::*;

const DATABASE: &str = "shop";
const HIDDEN: (&str, &str) = ("customers", "recovery_code");

fn tables(schema: &str) -> Vec<CatalogTable> {
    let table = |name: &str, columns: &[&str]| CatalogTable {
        has_restricted_columns: false,
        schema: schema.into(),
        name: name.into(),
        kind: RelationKind::Table,
        columns: columns.iter().map(|c| column(c, "TEXT")).collect(),
        indexes: vec![],
        foreign_keys: vec![],
        triggers: vec![],
        checks: Vec::new(),
        approximate_rows: None,
        comment: None,
    };
    vec![
        table(HIDDEN.0, &["id", "email", HIDDEN.1]),
        table("orders", &["id", "customer_id", "total"]),
    ]
}

fn sql_of(script: AccessScript) -> String {
    match script {
        AccessScript::Script { sql, .. } => sql,
        other => panic!("{other:?}"),
    }
}

/// The three scripts of an engine, by the comment above each in the document.
async fn scripts(h: &Harness, project: &ProjectId, dialect: Dialect) -> Vec<(String, String)> {
    let (engine, schema, host, port) = match dialect {
        Dialect::Postgres => ("postgres", "public", "db.test", 5432),
        Dialect::Mysql => ("mysql", DATABASE, "my.test", 3306),
        Dialect::Sqlite => panic!("SQLite has no accounts"),
    };
    let db = add_server(h, &format!("{host}:{port}"));
    *db.catalog.lock().unwrap() = tables(schema);
    let server = DraftServer {
        database: DATABASE.into(),
        ..server(host, port, "admin")
    };
    let mut open = draft(project, engine);
    open.endpoint = match dialect {
        Dialect::Postgres => DraftEndpoint::Postgres { server },
        _ => DraftEndpoint::Mysql { server },
    };
    let mut restricted = open.clone();
    restricted.restricted_columns = vec![RestrictedColumn {
        table: HIDDEN.0.into(),
        column: HIDDEN.1.into(),
    }];
    let open = check(h, open, keep()).await;
    let restricted = check(h, restricted, keep()).await;
    vec![
        (format!("{engine} reader"), sql_of(open.access_script)),
        (
            format!("{engine} reader restricted"),
            sql_of(restricted.access_script),
        ),
        (format!("{engine} changes"), sql_of(open.change_script)),
    ]
}

/// The document with each script below its comment.
fn with_scripts(document: &str, scripts: &[(String, String)]) -> String {
    scripts
        .iter()
        .fold(document.to_owned(), |document, (label, sql)| {
            let comment = format!("<!-- script: {label} -->\n\n```sql\n");
            let (head, rest) = document
                .split_once(&comment)
                .unwrap_or_else(|| panic!("docs/accounts.md has no place for: {label}"));
            let (_, tail) = rest.split_once("```").expect("the end of the script");
            format!("{head}{comment}{sql}```{tail}")
        })
}

#[tokio::test]
async fn the_accounts_document_shows_the_scripts_mirno_writes() {
    let h = Harness::new().await;
    let p = project(&h, "Mine").await;
    let mut written = scripts(&h, &p, Dialect::Postgres).await;
    written.extend(scripts(&h, &p, Dialect::Mysql).await);

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/accounts.md");
    let document = std::fs::read_to_string(&path).expect("docs/accounts.md");
    let current = with_scripts(&document, &written);
    if std::env::var_os("MIRNO_WRITE_DOCS").is_some() {
        std::fs::write(&path, current).unwrap();
        return;
    }
    assert_eq!(
        document, current,
        "docs/accounts.md is out of date. Run the core setup tests with MIRNO_WRITE_DOCS=1."
    );
}
