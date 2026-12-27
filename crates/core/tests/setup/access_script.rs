//! The script that creates a read-only login.

use crate::common::*;
use crate::support::*;
use mirno_contracts::*;

fn catalog_table(name: &str, kind: RelationKind, columns: &[(&str, bool)]) -> CatalogTable {
    CatalogTable {
        has_restricted_columns: false,
        schema: "public".into(),
        name: name.into(),
        kind,
        columns: columns
            .iter()
            .map(|(n, generated)| CatalogColumn {
                generated: *generated,
                ..column(n, "TEXT")
            })
            .collect(),
        indexes: vec![],
        foreign_keys: vec![],
        triggers: vec![],
        checks: Vec::new(),
        approximate_rows: None,
        comment: None,
    }
}

fn script_of(report: &CheckReport) -> (String, Vec<String>) {
    sql_of(&report.access_script)
}

fn sql_of(script: &AccessScript) -> (String, Vec<String>) {
    match script {
        AccessScript::Script { sql, notes } => (sql.clone(), notes.clone()),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn the_postgres_script_quotes_hostile_names_and_leaves_out_restricted_columns() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    *db.catalog.lock().unwrap() = vec![
        catalog_table(
            "people",
            RelationKind::Table,
            &[
                ("id", false),
                ("email", false),
                ("ssn\"; DROP TABLE x; --", false),
                ("gen", true),
            ],
        ),
        catalog_table("odd\"name", RelationKind::Table, &[("id", false)]),
        catalog_table("v_people", RelationKind::View, &[("id", false)]),
    ];
    let p = project(&h, "Mine").await;
    let mut d = draft(&p, "A");
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.user = "admin".into();
        server.database = "app\"db".into();
        server.schema = Some("pub\"lic".into());
    }
    let renamed: Vec<CatalogTable> = db
        .catalog
        .lock()
        .unwrap()
        .iter()
        .cloned()
        .map(|t| CatalogTable {
            has_restricted_columns: false,
            schema: "pub\"lic".into(),
            ..t
        })
        .collect();
    *db.catalog.lock().unwrap() = renamed;
    d.restricted_columns = vec![
        RestrictedColumn {
            table: "PEOPLE".into(),
            column: "Email".into(),
        },
        RestrictedColumn {
            table: "people".into(),
            column: "ssn\"; DROP TABLE x; --".into(),
        },
    ];
    let report = check(&h, d, keep()).await;
    let (sql, notes) = script_of(&report);
    assert!(
        sql.contains(
            "CREATE ROLE \"mirno_reader\" LOGIN PASSWORD <REPLACE_WITH_A_STRONG_PASSWORD>"
        ),
        "{sql}"
    );
    assert!(sql.contains("GRANT CONNECT ON DATABASE \"app\"\"db\""));
    assert!(sql.contains("GRANT USAGE ON SCHEMA \"pub\"\"lic\""));
    assert!(
        sql.contains("GRANT SELECT (\"id\") ON TABLE \"pub\"\"lic\".\"people\""),
        "{sql}"
    );
    assert!(sql.contains("GRANT SELECT ON TABLE \"pub\"\"lic\".\"odd\"\"name\""));
    assert!(!sql.contains("v_people"));
    assert!(!sql.contains("email") && !sql.contains("\"gen\""));
    assert!(!sql.contains("ALL TABLES"));
    assert!(sql.lines().all(|l| l.is_empty() || l.ends_with(';')));
    assert!(!sql.contains(SENTINEL));
    assert!(notes.iter().any(|n| n.contains("Views")));
    assert!(notes.iter().any(|n| n.contains("Generated")));
}

#[tokio::test]
async fn the_script_leaves_out_restricted_names_whatever_their_case_or_alphabet() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    *db.catalog.lock().unwrap() = vec![catalog_table(
        "\u{c9}l\u{e8}ves",
        RelationKind::Table,
        &[("id", false), ("Pr\u{c9}nom", false)],
    )];
    let p = project(&h, "Mine").await;
    let mut d = draft(&p, "A");
    d.restricted_columns = vec![RestrictedColumn {
        table: "\u{e9}l\u{c8}ves".into(),
        column: "pr\u{e9}nom".into(),
    }];
    let (sql, _) = script_of(&check(&h, d, keep()).await);
    assert!(sql.contains("GRANT SELECT (\"id\") ON TABLE"), "{sql}");
    assert!(!sql.contains("nom"), "{sql}");
}

#[tokio::test]
async fn the_script_without_restricted_columns_grants_the_whole_schema() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let report = check(&h, draft(&p, "A"), keep()).await;
    let (sql, _) = script_of(&report);
    assert!(
        sql.contains("GRANT SELECT ON ALL TABLES IN SCHEMA \"public\" TO \"mirno_reader\";"),
        "{sql}"
    );
}

#[tokio::test]
async fn the_mysql_script_escapes_names_and_grants_the_metadata_lock_table() {
    let h = Harness::new().await;
    let db = add_server(&h, "my.test:3306");
    *db.catalog.lock().unwrap() = [
        catalog_table("t`x", RelationKind::Table, &[("a", false), ("b`c", false)]),
        catalog_table("open", RelationKind::Table, &[("a", false)]),
    ]
    .map(|table| CatalogTable {
        has_restricted_columns: false,
        schema: "ap_p%".into(),
        ..table
    })
    .to_vec();
    let p = project(&h, "Mine").await;
    let mut d = draft(&p, "M");
    d.endpoint = DraftEndpoint::Mysql {
        server: DraftServer {
            database: "ap_p%".into(),
            user: "o'brien\\".into(),
            ..server("my.test", 3306, "x")
        },
    };
    let report = check(&h, d.clone(), keep()).await;
    let (sql, notes) = script_of(&report);
    // The grant covers the whole database, so the notes must not promise less.
    let notes = notes.join(" ");
    assert!(notes.contains("created later"), "{notes}");
    assert!(!notes.contains("needs its own grant"), "{notes}");
    assert!(sql.contains("CREATE USER 'mirno_reader'@<CLIENT_HOST> IDENTIFIED BY <REPLACE_WITH_A_STRONG_PASSWORD>;"), "{sql}");
    assert!(sql.contains("GRANT SELECT ON `ap\\_p\\%`.* TO"), "{sql}");
    let locks = "GRANT SELECT ON performance_schema.metadata_locks TO";
    assert!(sql.contains(locks));
    let (sql, _) = sql_of(&report.change_script);
    assert!(
        sql.contains("GRANT SELECT, UPDATE ON `ap\\_p\\%`.* TO 'mirno_writer'@"),
        "{sql}"
    );
    assert!(sql.contains(locks), "{sql}");
    d.restricted_columns = vec![RestrictedColumn {
        table: "t`x".into(),
        column: "b`c".into(),
    }];
    let report = check(&h, d.clone(), keep()).await;
    let (sql, _) = script_of(&report);
    assert!(
        sql.contains("GRANT SELECT (`a`) ON `ap_p%`.`t``x`"),
        "{sql}"
    );
    assert!(!sql.contains("b``c"));
    let (sql, notes) = sql_of(&report.change_script);
    assert!(
        sql.contains("GRANT SELECT (`a`) ON `ap_p%`.`t``x`"),
        "{sql}"
    );
    assert!(
        sql.contains("GRANT SELECT, UPDATE ON `ap_p%`.`open`"),
        "{sql}"
    );
    assert!(!sql.contains("b``c"));
    assert!(notes.iter().any(|n| n.contains("does not change a table")));

    // With nothing left to change there is no account to make.
    db.catalog.lock().unwrap().pop();
    let report = check(&h, d, keep()).await;
    assert!(matches!(
        report.change_script,
        AccessScript::Unavailable { reason } if reason.contains("Every table")
    ));
}

#[tokio::test]
async fn the_script_creates_an_account_other_than_the_checked_one_and_names_columns_it_cannot_find()
{
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    *db.catalog.lock().unwrap() = vec![catalog_table(
        "people",
        RelationKind::Table,
        &[("id", false), ("email", false)],
    )];
    let p = project(&h, "Mine").await;
    let mut d = draft(&p, "A");
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.user = "Mirno_Reader".into();
    }
    d.restricted_columns = vec![RestrictedColumn {
        table: "people".into(),
        column: "e_mail".into(),
    }];
    let (sql, notes) = script_of(&check(&h, d, keep()).await);
    assert!(sql.contains("CREATE ROLE \"mirno_reader_2\""), "{sql}");
    assert!(
        notes.iter().any(|n| n.contains("people.e_mail")),
        "{notes:?}"
    );
    assert!(notes.iter().any(|n| n.contains("mirno_reader_2")));
}

#[tokio::test]
async fn without_a_readable_catalog_there_is_no_script() {
    let h = Harness::new().await;
    let p = project(&h, "Mine").await;
    // Nothing answers at this address, so no catalog can be read.
    let restricted = RestrictedColumn {
        table: "t".into(),
        column: "c".into(),
    };
    for columns in [vec![], vec![restricted]] {
        let mut d = draft(&p, "A");
        d.restricted_columns = columns;
        let report = check(&h, d, keep()).await;
        assert_eq!(report.outcome, CheckOutcome::Failed);
        match report.access_script {
            AccessScript::Unavailable { reason } => {
                assert!(reason.contains("could not be read"), "{reason}")
            }
            other => panic!("{other:?}"),
        }
    }
}

#[tokio::test]
async fn a_sqlite_file_needs_no_script() {
    let h = Harness::new().await;
    let p = project(&h, "Mine").await;
    let file = h.dir.join("sample.sqlite");
    std::fs::write(&file, b"").unwrap();
    h.connector
        .add(&file.to_string_lossy(), FakeDb::new("file"));
    let mut d = draft(&p, "File");
    d.endpoint = DraftEndpoint::Sqlite {
        path: file.to_string_lossy().into(),
    };
    let report = check(&h, d, keep()).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
    assert_eq!(report.access_script, AccessScript::NotNeeded);
    assert_eq!(report.change_script, AccessScript::NotNeeded);
}

#[tokio::test]
async fn the_script_for_changes_adds_the_right_to_update_and_on_local_the_rest_for_rows() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    *db.catalog.lock().unwrap() = vec![
        catalog_table(
            "people",
            RelationKind::Table,
            &[("id", false), ("email", false), ("name", false)],
        ),
        catalog_table("teams", RelationKind::Table, &[("id", false)]),
    ];
    let p = project(&h, "Mine").await;
    let mut d = draft(&p, "A");
    d.environment = Environment::Production;
    let (sql, notes) = sql_of(&check(&h, d.clone(), keep()).await.change_script);
    assert!(sql.contains("CREATE ROLE \"mirno_writer\" LOGIN"), "{sql}");
    assert!(
        sql.contains("GRANT SELECT, UPDATE ON ALL TABLES IN SCHEMA \"public\""),
        "{sql}"
    );
    assert!(notes.iter().any(|n| n.contains("the account for changes")));

    d.restricted_columns = vec![RestrictedColumn {
        table: "people".into(),
        column: "email".into(),
    }];
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.user = "mirno_writer_2".into();
        server.change_user = Some("mirno_writer".into());
    }
    let report = check(&h, d.clone(), keep()).await;
    let (sql, _) = sql_of(&report.change_script);
    assert!(sql.contains("CREATE ROLE \"mirno_writer_3\""), "{sql}");
    assert!(
        sql.contains(
            "GRANT SELECT (\"id\", \"name\"), UPDATE (\"id\", \"name\") ON TABLE \"public\".\"people\""
        ),
        "{sql}"
    );
    assert!(sql.contains("GRANT SELECT, UPDATE ON TABLE \"public\".\"teams\""));
    assert!(!sql.contains("email"), "{sql}");
    // Rows are added and deleted on Local only, and not where a column is restricted.
    let mut local = d.clone();
    local.environment = Environment::Local;
    let (sql, _) = sql_of(&check(&h, local.clone(), keep()).await.change_script);
    assert!(
        sql.contains("GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE \"public\".\"teams\""),
        "{sql}"
    );
    assert!(sql.contains("UPDATE (\"id\", \"name\") ON TABLE \"public\".\"people\""));
    assert!(
        !sql.contains("INSERT (") && !sql.contains("DELETE ("),
        "{sql}"
    );
    local.restricted_columns.clear();
    let (sql, _) = sql_of(&check(&h, local, keep()).await.change_script);
    assert!(
        sql.contains("GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES"),
        "{sql}"
    );
    assert!(
        sql.contains("GRANT USAGE ON ALL SEQUENCES IN SCHEMA \"public\""),
        "{sql}"
    );
    // The script for reading gives no more than before.
    assert!(!script_of(&report).0.contains("UPDATE"));
}
