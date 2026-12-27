#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "tests"
)]
//! Cells edited in a result, on real files: which results can be edited, what the change says that
//! comes out, and that it writes exactly those cells after a review.

mod common;

use common::*;
use mirno_contracts::*;
use std::sync::atomic::Ordering;

const PORTS: &str = "CREATE TABLE ports (
    land TEXT, code TEXT, name TEXT NOT NULL, depth DECIMAL(6,2), crane BOOLEAN, opened DATE,
    loose, plan BLOB, PRIMARY KEY (land, code));
  INSERT INTO ports VALUES ('SI', 'KOP', 'Koper', 18.5, 1, '1957-05-23', 7, x'00'),
    ('IT', 'KOP', 'Copy', NULL, 0, NULL, 'a', NULL),
    ('SI', 'IZO', 'Izola', 3, NULL, NULL, NULL, NULL);
  CREATE TABLE sums (id INTEGER PRIMARY KEY, a INT, twice INT GENERATED ALWAYS AS (a * 2));
  CREATE VIEW names AS SELECT id, status FROM accounts;";

fn cell(result: &ResultSummary, row: u32, column: usize, value: Option<&str>) -> CellEdit {
    CellEdit {
        row,
        column_id: result.columns[column].id.clone(),
        value: value.map(str::to_owned),
    }
}

fn reason(editing: ResultEditing) -> String {
    match editing {
        ResultEditing::ReadOnly { reason } => reason,
        ResultEditing::Editable { .. } => panic!("it can be edited"),
    }
}

#[tokio::test]
async fn one_edited_cell_becomes_a_change_that_waits_for_its_review() {
    let mut b = Bench::new().await;
    let original = b.rows(PROD);
    let result = b
        .read(
            PROD,
            "SELECT id, status, note FROM accounts ORDER BY id DESC",
        )
        .await;
    let draft = b
        .edit(
            &result.result_id,
            vec![cell(&result, 2, 1, Some("on hold"))],
        )
        .await
        .unwrap();
    assert_eq!(
        draft.proposed_sql,
        "UPDATE \"accounts\"\nSET \"status\" = 'on hold'\nWHERE \"id\" = 118"
    );
    assert_eq!(draft.title, "Change status in accounts");
    assert_eq!(draft.intent, "Edited by hand in a result: 1 cell in 1 row.");
    assert_eq!(
        (&draft.actor, &draft.state),
        (&Actor::Person, &ProposalState::Draft)
    );
    assert_eq!(b.rows(PROD), original);
    assert_eq!(b.files.writers.load(Ordering::SeqCst), 0);

    let subject = b.apply(&draft).await;
    assert_eq!(receipt(&subject).rows, 1);
    let mut expected = original;
    expected[1] = expected[1].replace("active", "on hold");
    assert_eq!(b.rows(PROD), expected);
}

#[tokio::test]
async fn several_cells_are_one_change_and_no_other_cell_is_touched() {
    let mut b = Bench::new().await;
    let result = b.read(LOCAL, "SELECT * FROM (SELECT 1) LIMIT 0").await;
    assert!(reason(b.editing(&result.result_id).await.unwrap()).contains("cannot tell"));
    let result = b
        .read(
            LOCAL,
            "SELECT a.id, a.status, a.note FROM accounts AS a ORDER BY a.id",
        )
        .await;
    let odd = "it's 'odd'\r\n''; DROP TABLE accounts; -- \\' ''";
    let draft = b
        .edit(
            &result.result_id,
            vec![
                cell(&result, 0, 2, None),
                cell(&result, 1, 2, Some(odd)),
                cell(&result, 3, 1, Some("active")),
                cell(&result, 2, 2, Some("")),
            ],
        )
        .await
        .unwrap();
    assert_eq!(draft.title, "Change 2 columns in accounts");
    assert_eq!(
        draft.intent,
        "Edited by hand in a result: 4 cells in 4 rows."
    );
    b.apply(&draft).await;
    assert_eq!(
        b.rows(LOCAL),
        [
            "104'active'NULL'c1'".to_owned(),
            format!("118'active''{}''c2'", odd.replace('\'', "''")),
            "203'active''''c3'".to_owned(),
            "300'active''y''c4'".to_owned(),
        ]
    );
}

#[tokio::test]
async fn the_same_value_for_several_rows_is_written_once() {
    let mut b = Bench::new().await;
    let result = b
        .read(LOCAL, "SELECT id, status FROM accounts ORDER BY id")
        .await;
    let same = |row| cell(&result, row, 1, Some("closed"));
    let draft = b
        .edit(&result.result_id, vec![same(2), same(0)])
        .await
        .unwrap();
    assert_eq!(
        draft.proposed_sql,
        "UPDATE \"accounts\"\nSET \"status\" = 'closed'\nWHERE \"id\" IN (104, 203)"
    );
}

#[tokio::test]
async fn a_column_with_fixed_values_offers_them_and_a_boolean_has_two() {
    let mut b = Bench::new().await;
    b.sql(
        LOCAL,
        "CREATE TABLE picks (id INTEGER PRIMARY KEY CHECK (id IN (1, 2)), on_air BOOLEAN,
           state TEXT NOT NULL CHECK (state IN ('new', 'it''s done')), note TEXT);
         INSERT INTO picks VALUES (1, 1, 'new', 'a')",
    );
    let sql = "SELECT id, state, on_air, note, state || '' FROM picks";
    let result = b.read(LOCAL, sql).await;
    let ResultEditing::Editable { columns, .. } = b.editing(&result.result_id).await.unwrap()
    else {
        panic!("it can be edited");
    };
    let choices: Vec<_> = columns.iter().map(|c| c.choices.join("|")).collect();
    assert_eq!(choices, ["", "new|it's done", "true|false", "", ""]);

    // Each of them is written as the value it stands for.
    let picked = vec![
        cell(&result, 0, 1, Some("it's done")),
        cell(&result, 0, 2, Some("false")),
    ];
    let draft = b.edit(&result.result_id, picked).await.unwrap();
    let subject = b.apply(&draft).await;
    assert_eq!(receipt(&subject).rows, 1);
}

/// SQLite keeps a boolean as a number. The review shows it as the table does.
#[tokio::test]
async fn the_review_shows_a_boolean_as_the_result_does() {
    let mut b = Bench::new().await;
    b.sql(
        LOCAL,
        "CREATE TABLE lamps (id INTEGER PRIMARY KEY, lit BOOLEAN, watts INTEGER);
         INSERT INTO lamps VALUES (1, 1, 1), (2, 7, 0)",
    );
    let result = b
        .read(LOCAL, "SELECT id, lit, watts FROM lamps ORDER BY id")
        .await;
    let edits = vec![
        cell(&result, 0, 1, Some("false")),
        cell(&result, 0, 2, Some("0")),
        cell(&result, 1, 1, Some("true")),
        cell(&result, 1, 2, Some("1")),
    ];
    let draft = b.edit(&result.result_id, edits).await.unwrap();
    let subject = b.preview(&draft).await.unwrap();
    let ProposalState::Previewed { plan, .. } = &subject.proposal.state else {
        panic!("{:?}", subject.proposal.state)
    };
    let shown = |row: usize, name: &str| {
        let of = |cells: &[NamedCell]| {
            let found = cells.iter().find(|cell| cell.column == name);
            found.map(|cell| cell.value.clone()).unwrap()
        };
        (of(&plan.rows[row].before), of(&plan.rows[row].after))
    };
    let bool = |v| Cell::Bool { v };
    assert_eq!(shown(0, "lit"), (bool(true), bool(false)));
    assert_eq!(shown(0, "watts"), (Cell::int(1), Cell::int(0)));
    // A number that stands for neither stays what it is.
    assert_eq!(shown(1, "lit"), (Cell::int(7), bool(true)));
}

/// What a column is called in the result says nothing about which one it is.
#[tokio::test]
async fn an_edit_goes_to_the_column_the_value_is_from() {
    let mut b = Bench::new().await;
    let sql = "SELECT note AS status, status AS id, id AS note, upper(note) AS shout \
               FROM accounts WHERE id = 203";
    let result = b.read(LOCAL, sql).await;
    let ResultEditing::Editable { table, columns, .. } =
        b.editing(&result.result_id).await.unwrap()
    else {
        panic!()
    };
    assert_eq!(table.name, "accounts");
    let open: Vec<bool> = columns.iter().map(|c| c.read_only.is_none()).collect();
    assert_eq!(open, [true, true, false, false]);
    let nullable: Vec<bool> = columns.iter().map(|c| c.nullable).collect();
    assert_eq!(nullable[..2], [true, false]);
    let draft = b
        .edit(&result.result_id, vec![cell(&result, 0, 0, Some("new"))])
        .await
        .unwrap();
    assert_eq!(
        draft.proposed_sql,
        "UPDATE \"accounts\"\nSET \"note\" = 'new'\nWHERE \"id\" = 203"
    );
}

#[tokio::test]
async fn a_key_of_two_columns_and_typed_values_find_the_right_row() {
    let mut b = Bench::new().await;
    b.sql(LOCAL, PORTS);
    let sql = "SELECT code, name, depth, crane, opened, loose, plan, land FROM ports \
               ORDER BY land DESC, code DESC";
    let result = b.read(LOCAL, sql).await;
    let ResultEditing::Editable { columns, .. } = b.editing(&result.result_id).await.unwrap()
    else {
        panic!()
    };
    let locked: Vec<usize> = (0..columns.len())
        .filter(|&at| columns[at].read_only.is_some())
        .collect();
    assert_eq!(locked, [0, 6, 7]);
    // Koper is first, Izola second and the one from Italy last.
    let draft = b
        .edit(
            &result.result_id,
            vec![
                cell(&result, 0, 2, Some("19.25")),
                cell(&result, 0, 3, Some("false")),
                cell(&result, 0, 5, Some("8")),
                cell(&result, 2, 4, Some("1990-01-02")),
                cell(&result, 2, 1, Some("Copparo")),
            ],
        )
        .await
        .unwrap();
    b.apply(&draft).await;
    let after = b
        .read(
            LOCAL,
            "SELECT land || ' ' || code || ' ' || name || ' ' || quote(depth) || ' ' || quote(crane) \
             || ' ' || quote(opened) || ' ' || quote(loose) FROM ports ORDER BY land, code",
        )
        .await;
    let request = Request::GetPage {
        result_id: after.result_id,
        sequence: 0,
    };
    let Response::GetPage { page } = b.h.req(request).await.unwrap() else {
        panic!()
    };
    let rows: Vec<Cell> = page.rows.into_iter().flatten().collect();
    assert_eq!(
        rows,
        [
            Cell::text("IT KOP Copparo NULL 0 '1990-01-02' 'a'"),
            Cell::text("SI IZO Izola 3 NULL NULL NULL"),
            Cell::text("SI KOP Koper 19.25 0 '1957-05-23' 8"),
        ]
    );
}

#[tokio::test]
async fn a_result_that_cannot_be_edited_says_why() {
    let mut b = Bench::new().await;
    b.sql(LOCAL, PORTS);
    for (sql, part) in [
        ("SELECT status, note FROM accounts", "Add id to the query"),
        ("SELECT name FROM ports", "Add land and code to the query"),
        ("SELECT a FROM keyless", "no primary key"),
        ("SELECT id, a FROM sums", "has a generated column"),
        ("SELECT id, status FROM names", "not an ordinary table"),
        (
            "SELECT a.id, k.a FROM accounts a, keyless k",
            "more than one table",
        ),
        (
            "SELECT DISTINCT id, status FROM accounts",
            "combines or groups",
        ),
    ] {
        let result = b.read(LOCAL, sql).await;
        let said = reason(b.editing(&result.result_id).await.unwrap());
        assert!(said.contains(part), "{sql}: {said}");
        let error = b
            .edit(&result.result_id, vec![cell(&result, 0, 0, Some("x"))])
            .await
            .unwrap_err();
        assert_eq!(
            (error.code, error.message),
            (ErrorCode::CapabilityDisabled, said)
        );
    }
    let error = b.editing(&"res_unknown".into()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ResultExpired);
}

#[tokio::test]
async fn an_edit_that_does_not_fit_is_refused_and_nothing_is_drafted() {
    let mut b = Bench::new().await;
    b.sql(LOCAL, PORTS);
    let result = b
        .read(LOCAL, "SELECT land, code, name, depth, opened FROM ports")
        .await;
    let long = "x".repeat(defaults().changes.value_max_bytes as usize + 1);
    let one = |row, column, value| vec![cell(&result, row, column, value)];
    let stranger = CellEdit {
        row: 0,
        column_id: "c99".into(),
        value: None,
    };
    let many = (0..=defaults().changes.rows_max)
        .map(|row| cell(&result, row, 2, Some("x")))
        .collect();
    for (edits, code, part) in [
        (vec![], ErrorCode::InvalidRequest, "no edited cell"),
        (
            one(0, 0, Some("AT")),
            ErrorCode::InvalidRequest,
            "This is the key",
        ),
        (
            one(0, 2, None),
            ErrorCode::InvalidRequest,
            "does not take NULL",
        ),
        (
            one(0, 3, Some("deep")),
            ErrorCode::InvalidRequest,
            "Row 1, depth: Write a number",
        ),
        (
            one(0, 4, Some("")),
            ErrorCode::InvalidRequest,
            "set it to NULL",
        ),
        (
            one(0, 2, Some(&long)),
            ErrorCode::InvalidRequest,
            "too long",
        ),
        (
            one(9, 2, Some("x")),
            ErrorCode::ResultExpired,
            "no longer kept",
        ),
        (
            vec![stranger],
            ErrorCode::InvalidRequest,
            "not part of the result",
        ),
        (many, ErrorCode::InvalidRequest, "at most"),
        (
            [one(0, 2, Some("x")), one(0, 2, Some("y"))].concat(),
            ErrorCode::InvalidRequest,
            "only one new value",
        ),
    ] {
        let error = b.edit(&result.result_id, edits).await.unwrap_err();
        assert_eq!(error.code, code, "{error:?}");
        assert!(error.message.contains(part), "{error:?}");
    }
    let request = Request::ListProposals {
        project_id: PROJECT.into(),
    };
    let Response::ListProposals { proposals } = b.h.req(request).await.unwrap() else {
        panic!()
    };
    assert!(proposals.is_empty());
}

/// The table was made anew between the query and the edit.
#[tokio::test]
async fn a_table_that_no_longer_fits_the_result_is_not_edited() {
    let mut b = Bench::new().await;
    b.sql(LOCAL, "CREATE TABLE plans (id INTEGER PRIMARY KEY, name TEXT); INSERT INTO plans VALUES (1, 'a');");
    let result = b.read(LOCAL, "SELECT * FROM plans").await;
    b.sql(
        LOCAL,
        "DROP TABLE plans; CREATE TABLE plans (name TEXT, id INTEGER PRIMARY KEY);",
    );
    let request = Request::GetCatalog {
        connection_id: LOCAL.into(),
        refresh: true,
    };
    b.h.req(request).await.unwrap();
    let said = reason(b.editing(&result.result_id).await.unwrap());
    assert!(said.contains("do not match the table plans"), "{said}");
}

/// Between the query and the edit the key got another column, which the result does not show.
#[tokio::test]
async fn the_key_of_the_table_as_it_is_now_decides() {
    let mut b = Bench::new().await;
    b.sql(LOCAL, "CREATE TABLE seats (id INTEGER PRIMARY KEY, name TEXT); INSERT INTO seats VALUES (1, 'a');");
    let result = b.read(LOCAL, "SELECT id, name FROM seats").await;
    let editing = b.editing(&result.result_id).await.unwrap();
    assert!(matches!(editing, ResultEditing::Editable { .. }));
    b.sql(
        LOCAL,
        "DROP TABLE seats; CREATE TABLE seats (hall INTEGER, id INTEGER, name TEXT, PRIMARY KEY (hall, id)); INSERT INTO seats VALUES (1, 1, 'a'), (2, 1, 'b');",
    );
    let error = b
        .edit(&result.result_id, vec![cell(&result, 0, 1, Some("x"))])
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::CapabilityDisabled);
    assert!(error.message.contains("Add hall to the query"), "{error:?}");
}

#[tokio::test]
async fn a_long_value_is_read_in_full_from_the_result_that_was_kept() {
    let mut b = Bench::new().await;
    let result = b
        .read(
            LOCAL,
            "SELECT 'short' AS a, printf('%.*c', 9000, 'x') AS b, printf('%.*c', 2000000, 'y') AS c",
        )
        .await;
    let ask = |row: u32, column: usize| {
        b.h.req(Request::GetCellValue {
            result_id: result.result_id.clone(),
            row,
            column_id: result.columns[column].id.clone(),
        })
    };
    let Response::GetCellValue { value } = ask(0, 1).await.unwrap() else {
        panic!()
    };
    assert_eq!(value, "x".repeat(9000));
    let message = async |row, column| ask(row, column).await.unwrap_err().message;
    assert_eq!(message(0, 0).await, "That value is not cut off.");
    assert_eq!(message(7, 1).await, "That value is not cut off.");
    assert_eq!(
        message(0, 2).await,
        "This value is too long to show in full. Select a part of it in the query."
    );
}
