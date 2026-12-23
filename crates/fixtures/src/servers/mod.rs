//! Renders the logical dataset for disposable PostgreSQL and MySQL servers.
//!
//! [`write_server_files`] produces everything the containers need: one initialization script per
//! engine, a throwaway certificate authority with a server certificate, and random passwords.
//! Nothing here connects to a server.

use certs::write_certificates;
use description::logins;
use mirno_contracts::Dialect;
use std::{fs, io, path::Path};

/// The server certificate names this host only, so connecting to `127.0.0.1` must fail the
/// host name check.
pub const SERVER_HOST: &str = "localhost";
/// Environment variable that holds the path of the description written for running servers.
pub const SERVERS_ENV: &str = "MIRNO_SERVERS";
const DESCRIPTION_FILE: &str = "servers.json";

mod certs;
mod description;
mod script;

pub use description::{FixtureServer, Login, Servers};
pub use script::init_script;

/// Writes the initialization scripts, certificates and `servers.json` into `dir`.
///
/// `dir` itself is made private to the current user. The files inside are readable by the
/// containers, whose users differ from the one running this.
///
/// # Errors
/// Returns an error when a file cannot be written or a certificate cannot be made.
pub fn write_server_files(dir: &Path) -> io::Result<Servers> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    let dir = fs::canonicalize(dir)?;
    let tls = dir.join("tls");
    for part in ["tls", "postgres", "mysql"] {
        fs::create_dir_all(dir.join(part))?;
    }
    write_certificates(&tls).map_err(io::Error::other)?;

    let mut postgres = logins();
    "postgres".clone_into(&mut postgres.admin.user);
    let mut mysql = logins();
    "root".clone_into(&mut mysql.admin.user);
    // Reviewed changes are not on MySQL yet.
    mysql.writers.clear();
    fs::write(
        dir.join("postgres/init.sql"),
        init_script(Dialect::Postgres, &postgres),
    )?;
    fs::write(
        dir.join("mysql/init.sql"),
        init_script(Dialect::Mysql, &mysql),
    )?;
    let servers = Servers {
        ca_file: tls.join("ca.pem"),
        other_ca_file: tls.join("other-ca.pem"),
        postgres,
        mysql,
    };
    fs::write(
        dir.join(DESCRIPTION_FILE),
        serde_json::to_vec_pretty(&servers).map_err(io::Error::other)?,
    )?;
    Ok(servers)
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_stable_and_readers_never_get_the_restricted_column() {
        let server = logins();
        for dialect in [Dialect::Postgres, Dialect::Mysql] {
            let script = init_script(dialect, &server);
            assert_eq!(script, init_script(dialect, &server));
            assert!(script.contains("SENTINEL-INJECTION"));
            let grants: Vec<&str> = script.lines().filter(|l| l.starts_with("GRANT")).collect();
            assert!(!grants.is_empty());
            assert!(grants.iter().all(|g| !g.contains("recovery_code")));
            assert!(
                !grants
                    .iter()
                    .any(|g| g.starts_with("GRANT SELECT ON accounts"))
            );
        }
    }

    #[test]
    fn user_names_fit_the_shortest_limit() {
        // MySQL allows 32 characters.
        let server = logins();
        let mut users = server.readers.values().chain(server.writers.values());
        assert!(users.all(|l| l.user.len() <= 32));
    }

    #[test]
    fn files_describe_two_servers_with_different_passwords() {
        let dir = tempfile::tempdir().expect("dir");
        let servers = write_server_files(dir.path()).expect("write");
        let text = fs::read(dir.path().join(DESCRIPTION_FILE)).expect("read");
        assert_eq!(
            serde_json::from_slice::<Servers>(&text).expect("parse"),
            servers
        );
        assert_ne!(
            servers.postgres.admin.password,
            servers.mysql.admin.password
        );
        assert!(servers.ca_file.is_file() && servers.other_ca_file.is_file());
    }
}
