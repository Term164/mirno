//! Refuses bad input in the service, whatever the window checked first.

use crate::{
    engine::{EngineRules, Schemas},
    rules::Rules,
    runtime::may_follow,
    util::invalid,
};
use mirno_contracts::{
    AgentReads, ConnectionDraft, ConnectionId, Dialect, DraftEndpoint, DraftServer, DraftSsh,
    DraftSshAuth, DraftTls, Environment, ProjectId, ServiceError, defaults::Setup,
};
use mirno_drivers::{Endpoint, ServerEndpoint, SshAuth, SshTunnel, TlsPolicy, is_loopback};
use mirno_policy::EnvironmentRules;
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
    pub agent_reads: AgentReads,
    pub follows_replaced: bool,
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

    /// See [`endpoint_label`].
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

/// File name or host and port, as the window and every dialog name it. Never a user name. A person
/// has to see wherever they decide something that others can read and change what is sent, so that
/// comes first, where a long name cannot push it out of sight.
pub(crate) fn endpoint_label(endpoint: &DraftEndpoint) -> String {
    let place = match endpoint {
        DraftEndpoint::Sqlite { path } => Path::new(path)
            .file_name()
            .map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned()),
        DraftEndpoint::Postgres { server } | DraftEndpoint::Mysql { server } => {
            format!("{}:{}", server.host, server.port)
        }
    };
    if is_exposed(endpoint) {
        format!("Unencrypted: {place}")
    } else {
        place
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
            DraftTls::Unencrypted => TlsPolicy::Unencrypted,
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

/// `SHA256:` followed by 43 base64 characters, the form OpenSSH prints.
pub(crate) fn is_fingerprint(text: &str) -> bool {
    text.strip_prefix("SHA256:").is_some_and(|rest| {
        rest.len() == 43
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
    })
}

impl Rules<'_> {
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
    pub(super) fn namespace(
        &self,
        field: &str,
        value: &str,
        dialect: Dialect,
    ) -> Result<String, ServiceError> {
        let name = self.text(field, value, self.limits.identifier_max_chars)?;
        let lower = name.to_lowercase();
        let reserved = EngineRules::of(dialect).reserves_a_prefix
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
}

/// Mirno's own files: everything in the data folder that is named after the metadata file, with its
/// journals and the copies the store sets aside. A connection to one of them would let a person
/// read Mirno's metadata through an agent, and a writer-capable engine open it twice.
pub(crate) fn is_own_file(path: &Path, data_dir: &Path) -> bool {
    let stem = Path::new(crate::service::DATABASE_FILE)
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let ours = |name: &std::ffi::OsStr| name.to_string_lossy().to_lowercase().starts_with(&stem);
    if path.file_name().is_some_and(ours)
        && path
            .parent()
            .is_some_and(|parent| same_dir(parent, data_dir))
    {
        return true;
    }
    // A link or a second hard link to one of our files.
    std::fs::read_dir(data_dir).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| ours(&entry.file_name()) && same_file(path, &entry.path()))
    })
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
    let name = rules.text("name", &draft.name, limits.name_max_chars)?;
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
    if draft.agent_reads == AgentReads::WithoutAsking
        && !EnvironmentRules::of(draft.environment).may_read_without_asking
    {
        return Err(invalid(
            "Only a connection marked Local can let agents read without asking. Choose another answer for this one.",
        ));
    }
    if draft.follows_replaced
        && !may_follow(endpoint.dialect(), &EnvironmentRules::of(draft.environment))
    {
        return Err(invalid(
            "New copies can take the place of a PostgreSQL database only, and not on Production.",
        ));
    }
    Ok(ValidDraft {
        connection_id: draft.connection_id.clone(),
        project_id: draft.project_id.clone(),
        base_revision: draft.base_revision,
        name,
        environment: draft.environment,
        endpoint,
        restricted,
        agent_reads: draft.agent_reads,
        follows_replaced: draft.follows_replaced,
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
    let change_user = match server.change_user.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(other) if other == user => {
            return Err(invalid(
                "The account for changes must be another one than the account that reads.",
            ));
        }
        Some(other) => Some(rules.user("user name for changes", other)?),
    };
    let engine = EngineRules::of(dialect);
    let schema = match (&server.schema, engine.schemas) {
        (Some(schema), _) if schema.trim().is_empty() => None,
        (None, _) => None,
        (Some(schema), Schemas::Several(_)) => Some(rules.namespace("schema", schema, dialect)?),
        (Some(_), Schemas::Database | Schemas::One(_)) => {
            return Err(invalid(format!(
                "{} has no schema apart from the database. Leave the schema empty.",
                engine.name
            )));
        }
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
        DraftTls::Unencrypted => DraftTls::Unencrypted,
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
        change_user,
        tls,
        ssh,
    })
}

/// Whether the database is on the person's own computer: a file, or a server at a loopback address
/// without a tunnel. Behind a tunnel `localhost` is the SSH host.
pub(crate) fn is_on_this_computer(draft: &ValidDraft) -> bool {
    draft
        .server()
        .is_none_or(|server| server.ssh.is_none() && is_loopback(&server.host))
}

/// The loopback rule: that choice is only for a server on this machine, reached directly or from
/// the SSH host at the end of a tunnel. A server elsewhere needs a choice of its own. A check
/// reports it as a step; a save refuses it.
pub(crate) fn transport_problem(draft: &ValidDraft) -> Option<&'static str> {
    let server = draft.server()?;
    (matches!(server.tls, DraftTls::LoopbackOnly) && !is_loopback(&server.host))
        .then_some(TRANSPORT_REFUSED)
}

/// Shown when the loopback rule refuses a connection.
pub(crate) const TRANSPORT_REFUSED: &str =
    "This server is on another machine. Turn on TLS for it, or choose to connect unencrypted.";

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

/// Whether what is sent to the server crosses a network that others can read.
pub(crate) fn is_exposed(endpoint: &DraftEndpoint) -> bool {
    match endpoint {
        DraftEndpoint::Sqlite { .. } => false,
        DraftEndpoint::Postgres { server } | DraftEndpoint::Mysql { server } => {
            server.tls == DraftTls::Unencrypted
        }
    }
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

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;
    use mirno_contracts::defaults;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Rules {
        fields: Vec<Case>,
        loopback: Vec<String>,
        elsewhere: Vec<String>,
    }

    #[derive(Deserialize)]
    struct Case {
        field: String,
        value: String,
        accepted: bool,
        #[serde(default)]
        engine: Option<Dialect>,
    }

    /// The window reads the same file in `apps/desktop/src/lib/setup/validate.test.ts`.
    fn shared() -> Rules {
        serde_json::from_str(include_str!("../../../../tests/shared/input-rules.json")).unwrap()
    }

    fn full_path(rest: &str) -> String {
        std::env::temp_dir()
            .join(rest)
            .to_string_lossy()
            .into_owned()
    }

    /// A draft that passes, with every part of it in use, and `value` in one field.
    fn draft_with(case: &Case) -> ConnectionDraft {
        let mut draft = ConnectionDraft {
            connection_id: None,
            project_id: None,
            base_revision: None,
            name: "Billing".into(),
            environment: Environment::Local,
            endpoint: DraftEndpoint::Sqlite {
                path: full_path("shop.db"),
            },
            restricted_columns: Vec::new(),
            follows_replaced: false,
            agent_reads: AgentReads::Ask,
        };
        let value = case.value.clone();
        if case.field == "name" {
            draft.name = value;
            return draft;
        }
        if case.field == "sqlitePath" {
            draft.endpoint = DraftEndpoint::Sqlite { path: value };
            return draft;
        }
        let mut server = DraftServer {
            host: "db.example.test".into(),
            port: 5432,
            database: "shop".into(),
            schema: None,
            user: "reader".into(),
            change_user: None,
            tls: DraftTls::Verify { ca_file: None },
            ssh: None,
        };
        let mut ssh = DraftSsh {
            host: "jump.example.test".into(),
            port: 22,
            user: "me".into(),
            host_key: None,
            auth: DraftSshAuth::Agent,
        };
        match case.field.as_str() {
            "host" => server.host = value,
            "database" => server.database = value,
            "schema" => server.schema = Some(value),
            "user" => server.user = value,
            "changeUser" => server.change_user = Some(value),
            "caFile" => {
                server.tls = DraftTls::Verify {
                    ca_file: Some(value),
                }
            }
            "sshHost" => ssh.host = value,
            "sshUser" => ssh.user = value,
            "sshKeyPath" => ssh.auth = DraftSshAuth::KeyFile { path: value },
            other => panic!("no field {other}"),
        }
        server.ssh = Some(ssh);
        draft.endpoint = if case.engine == Some(Dialect::Mysql) {
            DraftEndpoint::Mysql { server }
        } else {
            DraftEndpoint::Postgres { server }
        };
        draft
    }

    #[test]
    fn a_field_is_judged_as_the_window_judges_it() {
        let dir = std::env::temp_dir().join("mirno-has-no-such-folder");
        for case in shared().fields {
            let judged = validate_draft(&draft_with(&case), &defaults().setup, &dir);
            assert_eq!(
                judged.is_ok(),
                case.accepted,
                "{} {:?}",
                case.field,
                case.value
            );
        }
    }

    #[test]
    fn the_same_hosts_are_this_computer() {
        let shared = shared();
        for host in shared.loopback {
            assert!(is_loopback(&host), "{host}");
        }
        for host in shared.elsewhere {
            assert!(!is_loopback(&host), "{host}");
        }
    }
}
