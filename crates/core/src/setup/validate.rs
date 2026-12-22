//! Refuses bad input in the service, whatever the window checked first.

use crate::util::invalid;
use mirno_contracts::{
    ConnectionDraft, ConnectionId, Dialect, DraftEndpoint, DraftServer, DraftSsh, DraftSshAuth,
    DraftTls, Environment, ProjectId, ServiceError, defaults::Setup,
};
use mirno_drivers::{Endpoint, ServerEndpoint, SshAuth, SshTunnel, TlsPolicy};
use std::path::{Path, PathBuf};

/// A draft that passed every rule. Strings are trimmed.
#[derive(Debug, Clone)]
pub(crate) struct ValidDraft {
    pub connection_id: Option<ConnectionId>,
    pub project_id: Option<ProjectId>,
    pub base_revision: Option<u32>,
    pub name: String,
    pub environment: Environment,
    pub endpoint: DraftEndpoint,
    /// Without duplicates, in the order given.
    pub restricted: Vec<(String, String)>,
}

impl ValidDraft {
    pub(crate) fn dialect(&self) -> Dialect {
        self.endpoint.dialect()
    }

    /// The database name shown and compared. For SQLite it is the file name without its extension.
    pub(crate) fn database(&self) -> String {
        match &self.endpoint {
            DraftEndpoint::Sqlite { path } => Path::new(path)
                .file_stem()
                .or_else(|| Path::new(path).file_name())
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
            DraftEndpoint::Postgres { server } | DraftEndpoint::Mysql { server } => {
                server.database.clone()
            }
        }
    }

    pub(crate) fn schema(&self) -> Option<String> {
        match &self.endpoint {
            DraftEndpoint::Postgres { server } => server.schema.clone(),
            _ => None,
        }
    }

    /// File name or host and port. Never a user name.
    pub(crate) fn label(&self) -> String {
        endpoint_label(&self.endpoint)
    }

    pub(crate) fn server(&self) -> Option<&DraftServer> {
        match &self.endpoint {
            DraftEndpoint::Postgres { server } | DraftEndpoint::Mysql { server } => Some(server),
            DraftEndpoint::Sqlite { .. } => None,
        }
    }
}

pub(crate) fn endpoint_label(endpoint: &DraftEndpoint) -> String {
    match endpoint {
        DraftEndpoint::Sqlite { path } => Path::new(path)
            .file_name()
            .map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned()),
        DraftEndpoint::Postgres { server } | DraftEndpoint::Mysql { server } => {
            format!("{}:{}", server.host, server.port)
        }
    }
}

/// The driver's view of a draft.
pub(crate) fn to_endpoint(endpoint: &DraftEndpoint) -> Endpoint {
    match endpoint {
        DraftEndpoint::Sqlite { path } => Endpoint::Sqlite {
            path: PathBuf::from(path),
        },
        DraftEndpoint::Postgres { server } => Endpoint::Postgres(to_server(server)),
        DraftEndpoint::Mysql { server } => Endpoint::Mysql(to_server(server)),
    }
}

fn to_server(server: &DraftServer) -> ServerEndpoint {
    ServerEndpoint {
        host: server.host.clone(),
        port: server.port,
        database: server.database.clone(),
        schema: server.schema.clone(),
        user: server.user.clone(),
        tls: match &server.tls {
            DraftTls::Verify { ca_file } => TlsPolicy::Verify {
                ca_file: ca_file.as_ref().map(PathBuf::from),
            },
            DraftTls::LoopbackOnly => TlsPolicy::LoopbackOnly,
        },
        ssh: server.ssh.as_ref().map(|ssh| SshTunnel {
            host: ssh.host.clone(),
            port: ssh.port,
            user: ssh.user.clone(),
            host_key: ssh.host_key.clone().unwrap_or_default(),
            auth: match &ssh.auth {
                DraftSshAuth::Agent => SshAuth::Agent,
                DraftSshAuth::KeyFile { path } => SshAuth::KeyFile {
                    path: PathBuf::from(path),
                },
            },
        }),
    }
}

/// True for `localhost` and literal loopback addresses. A name that merely resolves to loopback
/// does not count, because what it resolves to can change.
pub(crate) fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Characters that can reorder text, hide it or break a line. Names appear in native dialogs.
fn is_unsafe_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E007F}'
        )
}

/// `SHA256:` followed by 43 base64 characters, the form OpenSSH prints.
pub(crate) fn is_fingerprint(text: &str) -> bool {
    text.strip_prefix("SHA256:").is_some_and(|rest| {
        rest.len() == 43
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
    })
}

/// One field's rules. Messages name the field, because the window shows them beside it.
pub(crate) struct Rules<'a> {
    pub limits: &'a Setup,
}

impl Rules<'_> {
    /// Trimmed, not empty, not too long, no control or direction characters.
    fn text(&self, field: &str, value: &str, max: usize) -> Result<String, ServiceError> {
        let value = value.trim();
        if value.is_empty() {
            return Err(invalid(format!("Fill in the {field}.")));
        }
        if value.chars().count() > max {
            return Err(invalid(format!(
                "The {field} is longer than {max} characters."
            )));
        }
        if value.chars().any(is_unsafe_char) {
            return Err(invalid(format!(
                "The {field} contains a control or hidden character."
            )));
        }
        Ok(value.to_owned())
    }

    pub(crate) fn name(
        &self,
        field: &str,
        value: &str,
        max: usize,
    ) -> Result<String, ServiceError> {
        self.text(field, value, max)
    }

    fn host(&self, field: &str, value: &str) -> Result<String, ServiceError> {
        let host = self.text(field, value, self.limits.host_max_chars)?;
        let allowed =
            |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '[' | ']');
        if !host.chars().all(allowed) || host.starts_with('-') {
            return Err(invalid(format!(
                "The {field} can hold letters, digits, dots, dashes and, for an IPv6 address, colons."
            )));
        }
        Ok(host)
    }

    fn port(field: &str, port: u16) -> Result<u16, ServiceError> {
        if port == 0 {
            return Err(invalid(format!(
                "Port 0 is not a port. Use a number from 1 to 65535 for the {field}."
            )));
        }
        Ok(port)
    }

    fn user(&self, field: &str, value: &str) -> Result<String, ServiceError> {
        self.text(field, value, self.limits.user_max_chars)
    }

    /// A database or schema name. System databases cannot be the default.
    fn namespace(
        &self,
        field: &str,
        value: &str,
        dialect: Dialect,
    ) -> Result<String, ServiceError> {
        let name = self.text(field, value, self.limits.identifier_max_chars)?;
        let lower = name.to_lowercase();
        let reserved = dialect == Dialect::Postgres
            && lower.starts_with(&self.limits.postgres_reserved_prefix.to_lowercase());
        if reserved
            || self
                .limits
                .system_names
                .iter()
                .any(|system| system.eq_ignore_ascii_case(&name))
        {
            return Err(invalid(format!(
                "{name} is a system {field}. Choose the {field} that holds your data."
            )));
        }
        Ok(name)
    }

    fn absolute_path(&self, field: &str, value: &str) -> Result<String, ServiceError> {
        let path = self.text(field, value, self.limits.path_max_chars)?;
        if !Path::new(&path).is_absolute() {
            return Err(invalid(format!(
                "The {field} must be a full path that starts at the top of a drive or folder tree."
            )));
        }
        Ok(path)
    }

    fn identifier(&self, field: &str, value: &str) -> Result<String, ServiceError> {
        self.text(field, value, self.limits.identifier_max_chars)
    }
}

/// Mirno's own files. A connection to one of them would let a person read Mirno's metadata
/// through an agent, and a writer-capable engine open it twice.
pub(crate) fn is_own_file(path: &Path, data_dir: &Path) -> bool {
    use crate::service::DATABASE_FILE;
    let names: Vec<String> = ["", "-wal", "-shm", "-journal"]
        .iter()
        .map(|suffix| format!("{DATABASE_FILE}{suffix}"))
        .collect();
    let named_like_ours = path.file_name().is_some_and(|file_name| {
        let file_name = file_name.to_string_lossy();
        names.iter().any(|own| file_name.eq_ignore_ascii_case(own))
    });
    if named_like_ours
        && path
            .parent()
            .is_some_and(|parent| same_dir(parent, data_dir))
    {
        return true;
    }
    // A link or a second hard link to one of our files.
    names.iter().any(|own| same_file(path, &data_dir.join(own)))
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let (a, b) = (
        std::fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf()),
        std::fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf()),
    );
    a == b
}

#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

pub(crate) fn validate_draft(
    draft: &ConnectionDraft,
    limits: &Setup,
    data_dir: &Path,
) -> Result<ValidDraft, ServiceError> {
    let rules = Rules { limits };
    let name = rules.name("name", &draft.name, limits.name_max_chars)?;
    let endpoint = match &draft.endpoint {
        DraftEndpoint::Sqlite { path } => {
            let path = rules.absolute_path("file path", path)?;
            if is_own_file(Path::new(&path), data_dir) {
                return Err(invalid(
                    "That is Mirno's own data file. Choose the database file you want to read.",
                ));
            }
            DraftEndpoint::Sqlite { path }
        }
        DraftEndpoint::Postgres { server } => DraftEndpoint::Postgres {
            server: validate_server(&rules, server, Dialect::Postgres)?,
        },
        DraftEndpoint::Mysql { server } => DraftEndpoint::Mysql {
            server: validate_server(&rules, server, Dialect::Mysql)?,
        },
    };
    let restricted = validate_restricted(&rules, draft)?;
    Ok(ValidDraft {
        connection_id: draft.connection_id.clone(),
        project_id: draft.project_id.clone(),
        base_revision: draft.base_revision,
        name,
        environment: draft.environment,
        endpoint,
        restricted,
    })
}

fn validate_restricted(
    rules: &Rules<'_>,
    draft: &ConnectionDraft,
) -> Result<Vec<(String, String)>, ServiceError> {
    if draft.restricted_columns.len() > rules.limits.restricted_columns_max {
        return Err(invalid(format!(
            "A connection can restrict at most {} columns.",
            rules.limits.restricted_columns_max
        )));
    }
    let mut out: Vec<(String, String)> = Vec::new();
    for entry in &draft.restricted_columns {
        let table = rules.identifier("restricted table name", &entry.table)?;
        let column = rules.identifier("restricted column name", &entry.column)?;
        let known = out.iter().any(|(t, c)| {
            t.to_lowercase() == table.to_lowercase() && c.to_lowercase() == column.to_lowercase()
        });
        if !known {
            out.push((table, column));
        }
    }
    Ok(out)
}

fn validate_server(
    rules: &Rules<'_>,
    server: &DraftServer,
    dialect: Dialect,
) -> Result<DraftServer, ServiceError> {
    let host = rules.host("host", &server.host)?;
    let port = Rules::port("port", server.port)?;
    let database = rules.namespace("database", &server.database, dialect)?;
    let user = rules.user("user name", &server.user)?;
    let schema = match (&server.schema, dialect) {
        (Some(schema), Dialect::Postgres) if !schema.trim().is_empty() => {
            Some(rules.namespace("schema", schema, dialect)?)
        }
        (Some(schema), Dialect::Mysql) if !schema.trim().is_empty() => {
            return Err(invalid(
                "MySQL has no schema apart from the database. Leave the schema empty.",
            ));
        }
        _ => None,
    };
    let tls = match &server.tls {
        DraftTls::Verify { ca_file } => DraftTls::Verify {
            ca_file: match ca_file {
                Some(path) if !path.trim().is_empty() => {
                    Some(rules.absolute_path("certificate file path", path)?)
                }
                _ => None,
            },
        },
        DraftTls::LoopbackOnly => DraftTls::LoopbackOnly,
    };
    let ssh = server
        .ssh
        .as_ref()
        .map(|ssh| validate_ssh(rules, ssh))
        .transpose()?;
    Ok(DraftServer {
        host,
        port,
        database,
        schema,
        user,
        tls,
        ssh,
    })
}

/// The loopback rule: no encryption is allowed only when the server is on this machine, reached
/// directly or from the SSH host at the end of a tunnel. A check reports it as a step; a save
/// refuses it.
pub(crate) fn transport_problem(draft: &ValidDraft) -> Option<&'static str> {
    let server = draft.server()?;
    (matches!(server.tls, DraftTls::LoopbackOnly) && !is_loopback(&server.host))
        .then_some(TRANSPORT_REFUSED)
}

/// Shown when the loopback rule refuses an unencrypted connection.
pub(crate) const TRANSPORT_REFUSED: &str =
    "This server is on another machine, so the connection must be encrypted. Turn on TLS for it.";

fn validate_ssh(rules: &Rules<'_>, ssh: &DraftSsh) -> Result<DraftSsh, ServiceError> {
    let host = rules.host("SSH host", &ssh.host)?;
    let port = Rules::port("SSH port", ssh.port)?;
    let user = rules.user("SSH user name", &ssh.user)?;
    if user.starts_with('-') || user.chars().any(char::is_whitespace) {
        return Err(invalid(
            "The SSH user name cannot start with a dash or hold spaces.",
        ));
    }
    let host_key = match ssh.host_key.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(key) if is_fingerprint(key) => Some(key.to_owned()),
        Some(_) => {
            return Err(invalid(
                "The SSH host key must look like SHA256: followed by 43 characters.",
            ));
        }
    };
    let auth = match &ssh.auth {
        DraftSshAuth::Agent => DraftSshAuth::Agent,
        DraftSshAuth::KeyFile { path } => DraftSshAuth::KeyFile {
            path: rules.absolute_path("SSH key file path", path)?,
        },
    };
    Ok(DraftSsh {
        host,
        port,
        user,
        host_key,
        auth,
    })
}

/// Saving needs a pinned host key. Checking may run without one, to learn it.
pub(crate) fn require_pinned_host_key(draft: &ValidDraft) -> Result<(), ServiceError> {
    if let Some(ssh) = draft.server().and_then(|s| s.ssh.as_ref())
        && ssh.host_key.is_none()
    {
        return Err(invalid(
            "Check the connection first and accept the SSH host key. A connection through SSH is saved with its host key.",
        ));
    }
    Ok(())
}

/// Whether `new` points at another server than `old`: another file, engine, host, port, database
/// or schema, or another SSH route to it. A different user, TLS policy or secret is the same
/// server, so what Mirno learned about its identity still applies.
pub(crate) fn endpoint_changed(old: &DraftEndpoint, new: &DraftEndpoint) -> bool {
    fn place(endpoint: &DraftEndpoint) -> Vec<String> {
        let (kind, server) = match endpoint {
            DraftEndpoint::Sqlite { path } => return vec!["sqlite".to_owned(), path.clone()],
            DraftEndpoint::Postgres { server } => ("postgres", server),
            DraftEndpoint::Mysql { server } => ("mysql", server),
        };
        let mut parts = vec![
            kind.to_owned(),
            server.host.to_lowercase(),
            server.port.to_string(),
            server.database.clone(),
            server.schema.clone().unwrap_or_default(),
        ];
        if let Some(ssh) = &server.ssh {
            parts.extend([ssh.host.to_lowercase(), ssh.port.to_string()]);
        }
        parts
    }
    place(old) != place(new)
}
