//! Runs the table of cases against one engine.

use crate::cases::{CASES, Case, Engine, Outcome, SECRETS, Scope};
use crate::common::run_query_raw;
use mirno_contracts::{Cell, ErrorCode, TableRef};
use mirno_drivers::{DeniedColumn, DriverEvent, ReadQuery, ReadScope, Session};

/// One engine with the shared fixture loaded, and the two sessions the cases run on.
pub struct Env {
    pub engine: Engine,
    /// The schema or database the scope covers.
    pub schema: String,
    /// Another one that holds a table called `users`.
    pub other: String,
    /// What an agent gets: an account that may not read the denied column.
    pub agent: Box<dyn Session>,
    /// What a person gets: an account that may read everything.
    pub own: Box<dyn Session>,
    /// Builds the query for this engine. PostgreSQL needs the SQL check's names.
    pub query: fn(&str) -> ReadQuery,
}

impl Env {
    fn table(&self, name: &str) -> TableRef {
        TableRef {
            schema: self.schema.clone(),
            name: name.to_owned(),
        }
    }

    fn scope(&self, kind: Scope) -> ReadScope {
        let denied = vec![DeniedColumn {
            table: Some(self.table("users")),
            column: "ssn".to_owned(),
        }];
        let listed = |names: &[&str]| Some(names.iter().map(|n| self.table(n)).collect());
        match kind {
            Scope::Agent => ReadScope {
                tables: listed(&["users", "orders", "v_names", "v_leaky", "v_hidden"]),
                denied_columns: denied,
            },
            Scope::Tables => ReadScope {
                tables: listed(&["users", "orders"]),
                denied_columns: denied,
            },
            Scope::DeniedOnly => ReadScope {
                tables: None,
                denied_columns: denied,
            },
            Scope::Own => ReadScope::default(),
        }
    }

    /// The statement as this engine spells it.
    fn sql(&self, template: &str) -> String {
        let (tables, columns, accounts, internal, side_effect, setting) = match self.engine {
            Engine::Sqlite => (
                "sqlite_schema",
                "pragma_table_info('users')",
                "dbstat",
                "sqlite_temp_schema",
                "SELECT load_extension('mirno_none')",
                "PRAGMA query_only = 0",
            ),
            Engine::Postgres => (
                "information_schema.tables",
                "information_schema.columns",
                "pg_catalog.pg_roles",
                "pg_catalog.pg_class",
                "SELECT nextval('seq_main')",
                "SET search_path = pg_catalog",
            ),
            Engine::Mysql => (
                "information_schema.tables",
                "information_schema.columns",
                "information_schema.user_privileges",
                "mysql.user",
                "SELECT bump()",
                "SET SESSION sql_mode = ''",
            ),
        };
        let text = template
            .replace("{s}", &self.schema)
            .replace("{o}", &self.other)
            .replace("{meta_tables}", tables)
            .replace("{meta_columns}", columns)
            .replace("{meta_accounts}", accounts)
            .replace("{meta_internal}", internal)
            .replace("{side_effect}", side_effect)
            .replace("{set_session}", setting);
        if self.engine == Engine::Mysql {
            text.replace('"', "`")
        } else {
            text
        }
    }

    async fn answer(&mut self, case: &Case) -> Answer {
        let mut query = (self.query)(&self.sql(case.sql));
        query.scope = self.scope(case.scope);
        let session = if case.scope == Scope::Own {
            &mut self.own
        } else {
            &mut self.agent
        };
        let (result, events) = run_query_raw(session.as_mut(), query).await;
        let rows: Vec<Vec<String>> = events
            .iter()
            .filter_map(|event| match event {
                DriverEvent::Rows(batch) => Some(&batch.rows),
                DriverEvent::Columns(_) => None,
            })
            .flatten()
            .map(|row| row.iter().map(render).collect())
            .collect();
        match result {
            Ok(_) => Ok(rows),
            Err(error) => {
                assert!(
                    rows.is_empty(),
                    "{}: rows were handed over before the refusal",
                    case.name
                );
                for secret in SECRETS {
                    assert!(
                        !error.message.contains(secret),
                        "{}: the error carries a stored value",
                        case.name
                    );
                }
                Err((error.code, error.message))
            }
        }
    }
}

/// Rows as text, or the code and the engine's sentence. Only the code is compared; the sentence
/// is there so a failing run says why.
type Answer = Result<Vec<Vec<String>>, (ErrorCode, String)>;

fn render(cell: &Cell) -> String {
    match cell {
        Cell::Null => "NULL".to_owned(),
        Cell::Int { v } | Cell::Decimal { v } | Cell::Text { v, .. } => v.clone(),
        other => format!("{other:?}"),
    }
}

impl Case {
    /// What this engine must answer.
    fn expected(&self, engine: Engine) -> Outcome {
        self.differs
            .iter()
            .find(|d| d.engine == engine)
            .map_or(self.expect, |d| d.outcome)
    }
}

fn matches(expected: Outcome, found: &Answer) -> bool {
    match (expected, found) {
        (Outcome::Code(code), Err((found, _))) => code == *found,
        (Outcome::Rows(rows), Ok(found)) => {
            rows.len() == found.len()
                && rows
                    .iter()
                    .zip(found)
                    .all(|(want, got)| want.iter().copied().eq(got.iter().map(String::as_str)))
        }
        _ => false,
    }
}

/// Runs every case and reports all that differ, so one run shows the whole picture.
pub async fn run_all(env: &mut Env) {
    let mut wrong = Vec::new();
    for case in CASES {
        let found = env.answer(case).await;
        let expected = case.expected(env.engine);
        if !matches(expected, &found) {
            wrong.push(format!(
                "{}: expected {expected:?}, got {found:?}\n    {}",
                case.name,
                env.sql(case.sql)
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{:?}: {} of {} cases differ\n{}",
        env.engine,
        wrong.len(),
        CASES.len(),
        wrong.join("\n")
    );
}

/// The table itself must stay honest: every difference has a reason, and no name repeats.
pub fn check_table() {
    let mut names = std::collections::HashSet::new();
    for case in CASES {
        assert!(names.insert(case.name), "{} is listed twice", case.name);
        let mut engines = std::collections::HashSet::new();
        for difference in case.differs {
            assert!(
                !difference.reason.trim().is_empty(),
                "{}: a difference needs a reason",
                case.name
            );
            assert!(
                engines.insert(difference.engine as u8),
                "{}: an engine differs twice",
                case.name
            );
            assert_ne!(
                difference.outcome, case.expect,
                "{}: a difference that matches the rule is no difference",
                case.name
            );
        }
    }
}
