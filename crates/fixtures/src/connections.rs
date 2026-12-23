//! Fixed projects and connections.

use crate::clock::dump_snapshot_at;
use crate::dataset::{Dataset, harbor, harbor::HarborKind, lumen, lumen::LumenKind};
use mirno_contracts::{ConnectionId, Dialect, Environment, Project, ProjectId};

pub const PROJECT_LUMEN: &str = "prj_lumen";
/// The one connection that gets the million-row table, for the slow-query scenario.
pub const ACTIVITY_CONNECTION: &str = "con_lumen_production";
pub const PROJECT_HARBOR: &str = "prj_harbor";

/// One synthetic database. The same description renders to every dialect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixtureConnection {
    pub id: ConnectionId,
    pub project_id: ProjectId,
    pub name: String,
    pub environment: Environment,
    pub dialect: Dialect,
    /// File name inside the fixture directory (SQLite).
    pub file_name: String,
    /// Database name. For SQLite this is the file name without its extension.
    pub database: String,
    /// Logical schema. SQLite exposes it as `main`.
    pub schema: Option<String>,
    /// RFC 3339, for dumps only.
    pub snapshot_at: Option<String>,
    /// `(table, column)` pairs whose values must be masked.
    pub restricted_columns: Vec<(String, String)>,
}

#[derive(Clone, Copy)]
enum Source {
    Lumen(LumenKind),
    Harbor(HarborKind),
}

struct Spec {
    id: &'static str,
    project: &'static str,
    name: &'static str,
    environment: Environment,
    database: &'static str,
    schema: &'static str,
    source: Source,
}

const SPECS: &[Spec] = &[
    Spec {
        id: "con_lumen_local",
        project: PROJECT_LUMEN,
        name: "Local",
        environment: Environment::Local,
        database: "lumen_local",
        schema: "core",
        source: Source::Lumen(LumenKind::Local),
    },
    Spec {
        id: "con_lumen_sandbox",
        project: PROJECT_LUMEN,
        name: "Sandbox",
        environment: Environment::Sandbox,
        database: "lumen_sandbox",
        schema: "core",
        source: Source::Lumen(LumenKind::Sandbox),
    },
    Spec {
        id: "con_lumen_dump",
        project: PROJECT_LUMEN,
        name: "Production dump",
        environment: Environment::ProductionDump,
        database: "lumen_dump",
        schema: "core",
        source: Source::Lumen(LumenKind::Dump),
    },
    Spec {
        id: "con_lumen_production",
        project: PROJECT_LUMEN,
        name: "Production",
        environment: Environment::Production,
        database: "lumen_production",
        schema: "core",
        source: Source::Lumen(LumenKind::Production),
    },
    Spec {
        id: "con_harbor_local",
        project: PROJECT_HARBOR,
        name: "Local",
        environment: Environment::Local,
        database: "harbor_local",
        schema: "ops",
        source: Source::Harbor(HarborKind::Local),
    },
    Spec {
        id: "con_harbor_unknown",
        project: PROJECT_HARBOR,
        name: "Warehouse replica",
        environment: Environment::Unclassified,
        database: "harbor_warehouse_replica",
        schema: "ops",
        source: Source::Harbor(HarborKind::WarehouseReplica),
    },
];

impl FixtureConnection {
    fn from_spec(spec: &Spec) -> Self {
        let lumen = matches!(spec.source, Source::Lumen(_));
        Self {
            id: ConnectionId::from(spec.id),
            project_id: ProjectId::from(spec.project),
            name: spec.name.to_owned(),
            environment: spec.environment,
            dialect: Dialect::Sqlite,
            file_name: format!("{}.sqlite", spec.database),
            database: spec.database.to_owned(),
            schema: Some(spec.schema.to_owned()),
            snapshot_at: (spec.environment == Environment::ProductionDump)
                .then(|| dump_snapshot_at().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
            restricted_columns: if lumen {
                vec![("accounts".to_owned(), "recovery_code".to_owned())]
            } else {
                Vec::new()
            },
        }
    }

    /// The rows behind this connection, or `None` for an ID that is not a fixture.
    /// Pure and deterministic.
    #[must_use]
    pub fn dataset(&self) -> Option<Dataset> {
        let spec = SPECS.iter().find(|s| s.id == self.id.as_str())?;
        Some(match spec.source {
            Source::Harbor(kind) => Dataset::Harbor(Box::new(harbor::dataset(kind))),
            Source::Lumen(kind) => Dataset::Lumen(Box::new(lumen::dataset(kind))),
        })
    }
}

#[must_use]
pub fn connections() -> Vec<FixtureConnection> {
    SPECS.iter().map(FixtureConnection::from_spec).collect()
}

#[must_use]
pub fn projects() -> Vec<Project> {
    vec![
        Project {
            id: ProjectId::from(PROJECT_LUMEN),
            name: "Lumen".to_owned(),
            default_connection_id: Some(ConnectionId::from("con_lumen_local")),
            sample_data: true,
        },
        Project {
            id: ProjectId::from(PROJECT_HARBOR),
            name: "Harbor".to_owned(),
            default_connection_id: Some(ConnectionId::from("con_harbor_local")),
            sample_data: true,
        },
    ]
}
