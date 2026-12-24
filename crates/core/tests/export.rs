//! Saving the rows of a result as a file.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

mod common;

use common::*;
use mirno_contracts::*;
use std::{path::PathBuf, sync::atomic::Ordering};

async fn save(
    b: &Bench,
    result: &ResultId,
    format: ExportFormat,
    answer: Option<PathBuf>,
) -> Result<Option<SavedFile>, ServiceError> {
    b.h.setup_host.chosen.lock().unwrap().push_back(answer);
    let request = Request::SaveResult {
        result_id: result.clone(),
        format,
    };
    match b.h.req(request).await? {
        Response::SaveResult { saved } => Ok(saved),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn every_kept_row_is_saved_where_the_person_said_with_long_values_whole() {
    let mut b = Bench::new().await;
    let result = b
        .read(
            LOCAL,
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 700) \
             SELECT i, CASE WHEN i = 600 THEN printf('%.*c', 9000, 'x') END AS note FROM n",
        )
        .await;
    assert!(result.pages > 1);
    let path = b.h.dir.join("mine.csv");
    let saved = save(&b, &result.result_id, ExportFormat::Csv, Some(path.clone()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        saved,
        SavedFile {
            name: "mine.csv".into(),
            rows: 700,
            not_whole: 0,
        }
    );
    let text = std::fs::read_to_string(&path).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 701);
    assert_eq!([lines[0], lines[1], lines[700]], ["i,note", "1,", "700,"]);
    assert_eq!(lines[600], format!("600,{}", "x".repeat(9000)));

    let audit = audit_until(&b.h.service, "export").await;
    let saved: Vec<_> = audit
        .iter()
        .filter(|event| event.kind == "export")
        .collect();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].rows, Some(700));
    assert_eq!(saved[0].outcome, "finished");
}

#[tokio::test]
async fn a_value_too_long_to_keep_is_counted() {
    let mut b = Bench::new().await;
    let result = b
        .read(
            LOCAL,
            "SELECT printf('%.*c', 2000000, 'y') AS a, x'00ff' AS b",
        )
        .await;
    let path = b.h.dir.join("a.json");
    let saved = save(&b, &result.result_id, ExportFormat::Json, Some(path))
        .await
        .unwrap()
        .unwrap();
    assert_eq!((saved.rows, saved.not_whole), (1, 2));
}

#[tokio::test]
async fn closing_the_dialog_saves_nothing_and_a_bad_place_says_so() {
    let mut b = Bench::new().await;
    let result = b.read(LOCAL, "SELECT 1 AS one").await;
    let id = &result.result_id;
    assert_eq!(save(&b, id, ExportFormat::Csv, None).await.unwrap(), None);

    let nowhere = b.h.dir.join("gone").join("a.csv");
    let error = save(&b, id, ExportFormat::Csv, Some(nowhere))
        .await
        .unwrap_err();
    assert_eq!(
        error.message,
        "The file could not be written. Nothing was saved."
    );
    let suggested = b.h.setup_host.suggested.lock().unwrap().clone();
    assert!(
        suggested.iter().all(|name| name.ends_with(".csv")),
        "{suggested:?}"
    );

    let error = save(&b, &"res_unknown".into(), ExportFormat::Csv, None)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ResultExpired);
}

#[tokio::test]
async fn there_is_one_file_dialog_at_a_time() {
    let mut b = Bench::new().await;
    let result = b.read(LOCAL, "SELECT 1 AS one").await;
    b.h.setup_host.keeps_open.store(true, Ordering::SeqCst);
    let picking = b.h.req(Request::ChooseProgram {
        provider_id: PROVIDER.into(),
    });
    let saving = async {
        give_time_to_wait().await;
        save(&b, &result.result_id, ExportFormat::Csv, None).await
    };
    let error = tokio::select! {
        _ = picking => panic!("nobody answered"),
        refused = saving => refused.unwrap_err(),
    };
    assert_eq!(error.code, ErrorCode::Busy);
}
