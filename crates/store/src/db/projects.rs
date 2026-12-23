//! Projects and their default connection.

use super::Db;
use crate::StoreError;
use mirno_contracts::{ConnectionId, Project, ProjectId};
use rusqlite::{OptionalExtension, Row, params};

impl Db<'_> {
    /// Inserts or renames a project. A default connection the person chose is kept.
    pub fn upsert_project(&self, project: &Project) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO projects (id, name, default_connection_id, sample_data) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, sample_data = excluded.sample_data",
            params![
                project.id.as_str(),
                project.name,
                project.default_connection_id.as_ref().map(ConnectionId::as_str),
                project.sample_data
            ],
        )?;
        Ok(())
    }

    pub fn get_project(&self, id: &ProjectId) -> Result<Option<Project>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, name, default_connection_id, sample_data FROM projects WHERE id = ?1",
                [id.as_str()],
                project_row,
            )
            .optional()?)
    }

    pub fn list_projects(&self) -> Result<Vec<Project>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, default_connection_id, sample_data FROM projects ORDER BY name, id",
        )?;
        let rows = stmt.query_map([], project_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn set_default_connection(
        &self,
        project: &ProjectId,
        connection: &ConnectionId,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE projects SET default_connection_id = ?2 WHERE id = ?1",
            params![project.as_str(), connection.as_str()],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }

    /// Renames a project. `None` when it does not exist.
    pub fn rename_project(
        &self,
        id: &ProjectId,
        name: &str,
    ) -> Result<Option<Project>, StoreError> {
        self.conn.execute(
            "UPDATE projects SET name = ?2 WHERE id = ?1",
            params![id.as_str(), name],
        )?;
        self.get_project(id)
    }

    /// Sets or clears a project's default connection.
    pub fn replace_default_connection(
        &self,
        project: &ProjectId,
        connection: Option<&ConnectionId>,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE projects SET default_connection_id = ?2 WHERE id = ?1",
            params![project.as_str(), connection.map(ConnectionId::as_str)],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }
}

fn project_row(r: &Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: ProjectId::from(r.get::<_, String>(0)?),
        name: r.get(1)?,
        default_connection_id: r.get::<_, Option<String>>(2)?.map(ConnectionId::from),
        sample_data: r.get(3)?,
    })
}
