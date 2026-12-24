//! Reads the functions and procedures of the connection's database, and the code of one object.
//!
//! MySQL shows a routine or a trigger only to an account with some right on it. An account that
//! may only read has none, so for most connections these lists are empty and say why.

use super::{
    catalog::{Listed, fetch},
    engine,
    rows::{ask, opt_text, text},
};
use mirno_contracts::{CatalogRoutine, DatabaseObjects, DefinedObject, RoutineKind};
use mysql_async::{Conn, Error};
use std::collections::BTreeMap;

const ROUTINES: &str = "SELECT ROUTINE_NAME, ROUTINE_TYPE, DTD_IDENTIFIER, ROUTINE_COMMENT, EXTERNAL_LANGUAGE \
    FROM information_schema.ROUTINES WHERE ROUTINE_SCHEMA = ? ORDER BY ROUTINE_NAME, ROUTINE_TYPE";
const PARAMETERS: &str = "SELECT SPECIFIC_NAME, ROUTINE_TYPE, PARAMETER_MODE, PARAMETER_NAME, DTD_IDENTIFIER \
    FROM information_schema.PARAMETERS WHERE SPECIFIC_SCHEMA = ? AND ORDINAL_POSITION > 0 \
    ORDER BY SPECIFIC_NAME, ROUTINE_TYPE, ORDINAL_POSITION";

const INCOMPLETE: &str = "MySQL shows functions, procedures and triggers only to an account with rights on them. Some may be missing here.";

fn kind(word: &str) -> RoutineKind {
    if word == "PROCEDURE" {
        RoutineKind::Procedure
    } else {
        RoutineKind::Function
    }
}

pub(crate) async fn load(
    conn: &mut Conn,
    database: &str,
) -> Result<Listed<DatabaseObjects>, Error> {
    let (Listed::Complete(routines), Listed::Complete(parameters)) = (
        fetch(conn, ROUTINES, database).await?,
        fetch(conn, PARAMETERS, database).await?,
    ) else {
        return Ok(Listed::TooMany);
    };
    if routines.len() + parameters.len() > engine::MAX_CATALOG_ROWS {
        return Ok(Listed::TooMany);
    }
    let mut arguments: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for row in &parameters {
        // A function only takes values in, so the mode says something for a procedure alone.
        let mode = opt_text(row, 2).filter(|_| kind(&text(row, 1)) == RoutineKind::Procedure);
        let words = [mode, opt_text(row, 3), opt_text(row, 4)];
        arguments
            .entry((text(row, 0), text(row, 1)))
            .or_default()
            .push(words.into_iter().flatten().collect::<Vec<_>>().join(" "));
    }
    let routines = routines
        .iter()
        .map(|row| {
            let (name, word) = (text(row, 0), text(row, 1));
            CatalogRoutine {
                schema: database.to_owned(),
                arguments: arguments
                    .remove(&(name.clone(), word.clone()))
                    .unwrap_or_default()
                    .join(", "),
                kind: kind(&word),
                name,
                returns: opt_text(row, 2).filter(|t| !t.is_empty()),
                language: opt_text(row, 4).filter(|t| !t.is_empty()),
                comment: opt_text(row, 3).filter(|t| !t.is_empty()),
            }
        })
        .collect();
    Ok(Listed::Complete(DatabaseObjects {
        routines,
        incomplete: Some(INCOMPLETE.to_owned()),
        ..DatabaseObjects::default()
    }))
}

/// The code of one object. `None` when it is gone, or when the account may not read it: the server
/// then gives an empty text or none.
pub(crate) async fn definition(
    conn: &mut Conn,
    database: &str,
    object: &DefinedObject,
) -> Result<Option<String>, Error> {
    let database = database.to_owned();
    let rows =
        match object {
            DefinedObject::View { name, .. } => {
                ask(
                    conn,
                    "SELECT VIEW_DEFINITION FROM information_schema.VIEWS \
                 WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?",
                    (database, name.clone()),
                )
                .await?
            }
            DefinedObject::Routine { name, routine, .. } => {
                let word = match routine {
                    RoutineKind::Procedure => "PROCEDURE",
                    RoutineKind::Function | RoutineKind::Aggregate => "FUNCTION",
                };
                ask(
                    conn,
                    "SELECT ROUTINE_DEFINITION FROM information_schema.ROUTINES \
                 WHERE ROUTINE_SCHEMA = ? AND ROUTINE_NAME = ? AND ROUTINE_TYPE = ?",
                    (database, name.clone(), word),
                )
                .await?
            }
            DefinedObject::Trigger { table, name, .. } => ask(
                conn,
                "SELECT CONCAT(ACTION_TIMING, ' ', EVENT_MANIPULATION, ' ON ', EVENT_OBJECT_TABLE, \
                 ' FOR EACH ROW ', ACTION_STATEMENT) FROM information_schema.TRIGGERS \
                 WHERE EVENT_OBJECT_SCHEMA = ? AND EVENT_OBJECT_TABLE = ? AND TRIGGER_NAME = ?",
                (database, table.clone(), name.clone()),
            )
            .await?,
        };
    Ok(rows
        .first()
        .and_then(|row| opt_text(row, 0))
        .filter(|sql| !sql.is_empty()))
}
