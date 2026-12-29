//! The text that stands for the server or the file that was reached.
//!
//! It is kept with connections and with the way back of a change, so how it is made never changes.
//! This is the one place that makes it, except for PostgreSQL, whose server writes it in
//! [`crate::postgres::IDENTITY_SQL`] in the same form, and the one place that takes it apart.
//!
//! - MySQL: `mysql:<server uuid>:<database>`
//! - PostgreSQL: `postgres:<system identifier>:<database oid>:<role>`, where the role is
//!   `primary`, or `standby` for a server that only replays another one
//! - SQLite: `sqlite:<path>:<file id>:birth=<birth time>:app=<application id>`, where the file id
//!   is `inode:<device or 0>:<inode>`, `index:<volume>:<index>` or `fileid:<volume>:<id>`

use std::path::Path;

/// The role of a PostgreSQL server that only replays another one.
const STANDBY: &str = "standby";

/// How many colons the end of an SQLite fingerprint has after the path, which can hold more of
/// them: the ones of the file id, of the birth time and of the application id.
const COLONS_AFTER_PATH: usize = 5;

pub(crate) fn mysql(uuid: &str, database: &str) -> String {
    format!("mysql:{uuid}:{database}")
}

/// `file_id` is the file's own number: `inode:..`, `index:..` or `fileid:..`.
pub(crate) fn sqlite(path: &Path, file_id: &str, birth: &str, application_id: u32) -> String {
    format!(
        "sqlite:{}:{file_id}:birth={birth}:app={application_id:x}",
        path.display()
    )
}

/// What a fingerprint says about the data behind it.
enum Named<'a> {
    Postgres {
        data: &'a str,
        role: &'a str,
    },
    Sqlite {
        file: &'a str,
    },
    /// MySQL gives a server that replays another one an identity of its own, so there is nothing
    /// to take apart.
    Other,
}

fn take_apart(fingerprint: &str) -> Named<'_> {
    if let Some(named) = fingerprint.strip_prefix("postgres:")
        && let Some((data, role)) = named.rsplit_once(':')
    {
        return Named::Postgres { data, role };
    }
    if let Some(named) = fingerprint.strip_prefix("sqlite:")
        && let Some((end, _)) = named.rmatch_indices(':').nth(COLONS_AFTER_PATH - 1)
        && let Some(file) = named.get(end..)
    {
        return Named::Sqlite { file };
    }
    Named::Other
}

/// Whether both lead to the same data, also under another name of a file or over a server that
/// replays the other one.
pub(crate) fn have_same_data(one: &str, other: &str) -> bool {
    one == other
        || match (take_apart(one), take_apart(other)) {
            (Named::Postgres { data: a, .. }, Named::Postgres { data: b, .. }) => a == b,
            (Named::Sqlite { file: a }, Named::Sqlite { file: b }) => a == b,
            _ => false,
        }
}

/// Whether `now` is another database of the server that `known` was on, in the same role. That is
/// what a database looks like after it was dropped and created again: PostgreSQL gives it a new
/// number. The names have to be compared as well, since two databases side by side look the same.
///
/// MySQL knows a database by its name, so a new copy there is the same one.
#[must_use]
pub fn is_other_on_same_server(known: &str, now: &str) -> bool {
    let (Named::Postgres { data: a, role: x }, Named::Postgres { data: b, role: y }) =
        (take_apart(known), take_apart(now))
    else {
        return false;
    };
    match (a.split_once(':'), b.split_once(':')) {
        (Some((one, old)), Some((other, new))) => one == other && old != new && x == y,
        _ => false,
    }
}

/// Whether the server only replays another one, so it cannot be written.
pub(crate) fn is_standby(fingerprint: &str) -> bool {
    matches!(take_apart(fingerprint), Named::Postgres { role, .. } if role == STANDBY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_engine_keeps_the_text_it_always_made() {
        assert_eq!(mysql("7f3a", "app"), "mysql:7f3a:app");
        assert_eq!(
            sqlite(Path::new("/data/a.db"), "inode:1:2a", "5f", 255),
            "sqlite:/data/a.db:inode:1:2a:birth=5f:app=ff"
        );
    }

    #[test]
    fn what_the_server_writes_is_what_is_taken_apart() {
        let sql = crate::postgres::IDENTITY_SQL;
        assert!(sql.contains("'postgres:'") && sql.contains(&format!("'{STANDBY}'")));
        assert!(sql.contains("'primary'"));
    }

    #[test]
    fn a_server_and_its_standby_have_the_same_data() {
        let main = "postgres:7001:16384:primary";
        assert!(have_same_data(main, "postgres:7001:16384:standby"));
        for other in [
            "postgres:7001:16385:primary",
            "postgres:7002:16384:primary",
            "mysql:7001:16384:primary",
        ] {
            assert!(!have_same_data(main, other), "{other}");
        }
        assert!(
            have_same_data("mysql:u:a", "mysql:u:a") && !have_same_data("mysql:u:a", "mysql:u:b")
        );
    }

    #[test]
    fn only_a_postgres_server_that_replays_another_is_a_standby() {
        assert!(is_standby("postgres:7001:16384:standby"));
        assert!(!is_standby("postgres:7001:16384:primary"));
        assert!(!is_standby("mysql:u:standby"));
    }

    #[test]
    fn a_database_made_again_is_another_one_on_the_same_server() {
        let known = "postgres:7001:16384:primary";
        assert!(is_other_on_same_server(
            known,
            "postgres:7001:20001:primary"
        ));
        for other in [
            known,
            "postgres:7002:20001:primary",
            "postgres:7001:20001:standby",
            "postgres:7001",
            "mysql:7001:20001:primary",
        ] {
            assert!(!is_other_on_same_server(known, other), "{other}");
        }
        assert!(!is_other_on_same_server("mysql:u:a", "mysql:u:b"));
    }

    #[test]
    fn a_path_may_hold_colons() {
        let id = ":index:1:2:birth=none:app=0";
        for path in [r"C:\data\a.sqlite", "/data/a:b.sqlite"] {
            let one = format!("sqlite:{path}{id}");
            let moved = format!("sqlite:/elsewhere/b.sqlite{id}");
            assert!(have_same_data(&one, &moved), "{path}");
            assert!(!have_same_data(
                &one,
                &format!("sqlite:{path}:index:1:3:birth=none:app=0")
            ));
        }
        assert!(!have_same_data("sqlite:short:1", "sqlite:short:1:2"));
        assert!(have_same_data("sqlite:short:1", "sqlite:short:1"));
        assert!(!have_same_data("mysql:u:a:1:2:3:4", "mysql:u:b:1:2:3:4"));
    }
}
