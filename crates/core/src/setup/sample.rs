//! The sample shop: a made-up database for a person who wants to look around first.
//!
//! It is written when they ask for it and saved like any connection of theirs, so they can edit and
//! remove it the same way. Agents have to ask before they read it, also like any other.

use super::{projects::is_project_name_taken, save::SaveDraft};
use crate::{Service, runtime::ConnRuntime, state::Serial, util::invalid};
use mirno_contracts::{
    AgentReads, Connection, ConnectionDraft, DraftEndpoint, DraftSecrets, Environment, Project,
    ProjectId, SecretChange, ServiceError, defaults::defaults,
};
use mirno_drivers::Endpoint;
use std::{
    collections::HashSet,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::Arc,
};

/// SQLite can leave these beside a database.
const BESIDE: [&str; 4] = ["", "-journal", "-wal", "-shm"];

/// Where the sample goes.
enum Place {
    /// A project that a person made and that has no connections.
    Empty(Project),
    /// A project of this name, still to be made.
    New(String),
}

impl Service {
    fn sample_file(&self) -> PathBuf {
        self.setup.data_dir.join(&defaults().sample.file_name)
    }

    fn on_sample(&self) -> Vec<Arc<ConnRuntime>> {
        let file = self.sample_file();
        let leads_there = |rt: &ConnRuntime| matches!(&rt.seed.endpoint, Endpoint::Sqlite { path } if *path == file);
        let mut found = self.connections.all();
        found.retain(|rt| leads_there(rt));
        found
    }

    /// Whether nothing needs the sample's file once this connection is gone.
    pub(super) fn is_last_on_sample(&self, rt: &ConnRuntime) -> bool {
        let on_it = self.on_sample();
        on_it.len() == 1 && on_it.iter().any(|other| other.id() == rt.id())
    }

    pub(crate) async fn add_sample(
        self: &Arc<Self>,
        request_id: &str,
    ) -> Result<Connection, ServiceError> {
        let serial = self.setup.serial().await;
        if let Some(rt) = self.on_sample().first() {
            return Ok(rt.view());
        }
        let file = self.sample_file();
        let path = file
            .to_str()
            .ok_or_else(|| invalid("The folder of Mirno's data has a name that cannot be used."))?
            .to_owned();
        let project = self.project_for_sample(&serial).await?;
        let draft = ConnectionDraft {
            connection_id: None,
            name: defaults().sample.name.clone(),
            project_id: Some(project.id),
            base_revision: None,
            environment: Environment::Local,
            endpoint: DraftEndpoint::Sqlite { path },
            agent_reads: AgentReads::Ask,
            restricted_columns: Vec::new(),
            follows_replaced: false,
        };
        mirno_drivers::write_sample(&file, self.clock.now().date_naive()).await?;
        let save = SaveDraft {
            draft,
            secrets: DraftSecrets {
                password: SecretChange::Keep,
                change_password: SecretChange::Keep,
                ssh_passphrase: SecretChange::Keep,
            },
            accept_database: None,
            keep_secrets_for_session_only: false,
            create_accounts: false,
            server: None,
        };
        match self.save_draft_in(&serial, request_id, save).await {
            Ok(saved) => Ok(saved.rt.view()),
            Err(error) => {
                self.delete_sample_file().await;
                Err(error)
            }
        }
    }

    async fn project_for_sample(&self, alone: &Serial<'_>) -> Result<Project, ServiceError> {
        let projects = self.db(|db| db.list_projects()).await?;
        match self.place_for_sample(&projects) {
            Place::Empty(project) => Ok(project),
            Place::New(name) => self.create_project_in(alone, &name).await,
        }
    }

    /// Made-up data never stands beside a person's own.
    fn place_for_sample(&self, projects: &[Project]) -> Place {
        let connections = self.connections.all();
        let used: HashSet<&ProjectId> = connections.iter().map(|rt| &rt.seed.project_id).collect();
        let own: Vec<&Project> = projects
            .iter()
            .filter(|project| self.is_user_project(project))
            .collect();
        if let Some(empty) = own.iter().find(|project| !used.contains(&project.id)) {
            return Place::Empty((*empty).clone());
        }
        let sample = &defaults().sample;
        let wanted = if own.is_empty() {
            &sample.project_name
        } else {
            &sample.name
        };
        let mut name = wanted.clone();
        let mut number = 1;
        while is_project_name_taken(projects, &name, None) {
            number += 1;
            name = format!("{wanted} {number}");
        }
        Place::New(name)
    }

    /// Deletes the sample's file when it was left behind: a system can refuse it while it is open.
    pub(crate) async fn sweep_sample_file(&self) {
        if self.on_sample().is_empty() {
            self.delete_sample_file().await;
        }
    }

    pub(super) async fn delete_sample_file(&self) {
        let file = self.sample_file();
        let deleted = tokio::task::spawn_blocking(move || delete(&file)).await;
        if !matches!(deleted, Ok(Ok(()))) {
            tracing::warn!(
                "the file of the sample could not be deleted. It goes at the next start"
            );
        }
    }
}

fn delete(file: &Path) -> std::io::Result<()> {
    for ending in BESIDE {
        let mut name = file.as_os_str().to_owned();
        name.push(ending);
        match std::fs::remove_file(PathBuf::from(name)) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}
