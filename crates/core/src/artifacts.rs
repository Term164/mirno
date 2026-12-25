//! Workspace tabs: loading, storing and what is kept only in memory.

use crate::{
    Service,
    runtime::ConnRuntime,
    util::{invalid, not_found, stamp},
};
use mirno_contracts::{
    Actor, Artifact, ArtifactId, ArtifactVersion, Cell, ChartSpec, ChartType, ColumnType,
    MessageId, QueryParam, ResultSummary, ServiceError, ThreadId,
};

/// A tab that starts with a query, made for an agent or external client.
pub(crate) struct NewRun<'a> {
    pub rt: &'a ConnRuntime,
    pub creator: &'a Actor,
    pub thread: Option<ThreadId>,
    pub title: &'a str,
    pub sql: &'a str,
    pub params: &'a [QueryParam],
    pub note: Option<String>,
    pub message_id: Option<MessageId>,
}

/// A version that has not produced a result. The store numbers versions added to a tab.
pub(crate) fn unrun_version(
    version: u32,
    sql: &str,
    params: &[QueryParam],
    created_at: String,
) -> ArtifactVersion {
    ArtifactVersion {
        version,
        sql: sql.to_owned(),
        params: params.to_vec(),
        chart: None,
        note: None,
        message_id: None,
        author: None,
        created_at,
        result: None,
        result_available: false,
    }
}

impl Service {
    /// Applies in-memory values and result availability to a stored artifact.
    pub(crate) fn overlay(&self, mut artifact: Artifact) -> Artifact {
        self.private_values.fill(&mut artifact);
        for version in &mut artifact.versions {
            version.result_available = version
                .result
                .as_ref()
                .is_some_and(|r| self.results.is_available(&r.result_id));
        }
        artifact
    }

    pub(crate) async fn load_artifact(&self, id: &ArtifactId) -> Result<Artifact, ServiceError> {
        let id = id.clone();
        let artifact = self
            .db(move |db| db.get_artifact(&id))
            .await?
            .ok_or_else(|| not_found("tab"))?;
        Ok(self.overlay(artifact))
    }

    /// Loads a tab after a change and shows it in every window.
    pub(crate) async fn reload_artifact(&self, id: &ArtifactId) -> Result<Artifact, ServiceError> {
        let artifact = self.load_artifact(id).await?;
        self.publish_artifact(&artifact).await;
        Ok(artifact)
    }

    /// Keeps values in memory when the connection must not keep them on disk.
    pub(crate) fn remember_params(
        &self,
        artifact: &ArtifactId,
        version: Option<u32>,
        params: &[QueryParam],
        rt: &ConnRuntime,
    ) {
        if !rt.persists_values() {
            self.private_values.remember(artifact, version, params);
        }
    }

    pub(crate) async fn insert_artifact(
        &self,
        rt: &ConnRuntime,
        artifact: &Artifact,
        creator: &Actor,
    ) -> Result<(), ServiceError> {
        let (stored, persist, creator) = (artifact.clone(), rt.persists_values(), creator.clone());
        self.db(move |db| db.insert_artifact(&stored, persist, &creator))
            .await
    }

    pub(crate) async fn create_run(
        &self,
        run: NewRun<'_>,
    ) -> Result<(ArtifactId, u32), ServiceError> {
        const FIRST: u32 = 1;
        let now = stamp(self.clock.now());
        let artifact = Artifact {
            id: ArtifactId::generate(),
            thread_id: run.thread,
            title: run.title.to_owned(),
            target: run.rt.target(),
            copied_from: None,
            draft_sql: run.sql.to_owned(),
            draft_params: run.params.to_vec(),
            versions: vec![ArtifactVersion {
                note: run.note,
                message_id: run.message_id,
                ..unrun_version(FIRST, run.sql, run.params, now.clone())
            }],
            updated_at: now,
        };
        self.insert_artifact(run.rt, &artifact, run.creator).await?;
        self.remember_params(&artifact.id, None, run.params, run.rt);
        self.remember_params(&artifact.id, Some(FIRST), run.params, run.rt);
        // The tab is stored. A window that misses this update reads it on its next load.
        let _ = self.reload_artifact(&artifact.id).await;
        Ok((artifact.id, FIRST))
    }

    /// Stores the chart of one version, or removes it, and shows the tab again.
    pub(crate) async fn store_chart(
        &self,
        artifact: &ArtifactId,
        version: u32,
        chart: Option<ChartSpec>,
    ) -> Result<Artifact, ServiceError> {
        let id = artifact.clone();
        self.db(move |db| db.set_version_chart(&id, version, chart.as_ref()))
            .await?;
        self.reload_artifact(artifact).await
    }
}

/// Whether a kind of chart needs a column for its axis, and one for its series. The window has the
/// same table in `chart/model.ts`, and `tests/shared/chart-needs.json` holds them together.
fn needs(chart: ChartType) -> (bool, bool) {
    match chart {
        ChartType::Histogram | ChartType::Number => (false, false),
        ChartType::Stacked | ChartType::Share | ChartType::Heatmap => (true, true),
        ChartType::Line | ChartType::Area | ChartType::Bar | ChartType::Scatter => (true, false),
    }
}

/// Checks a chart against the columns of the result it will be drawn from.
///
/// Engines report no type for computed columns. Then the loaded rows must prove the column is numeric.
pub(crate) fn validate_chart(
    chart: &ChartSpec,
    result: &ResultSummary,
    sample: Option<&[Vec<Cell>]>,
    max_text_chars: usize,
) -> Result<(), ServiceError> {
    let columns = &result.columns;
    let find = |id: &str| columns.iter().position(|c| c.id == id);
    let (needs_x, needs_series) = needs(chart.chart);
    if needs_x && chart.x_column_id.is_none() {
        return Err(invalid("This kind of chart needs an x column."));
    }
    if needs_series && chart.series_column_id.is_none() {
        return Err(invalid("This kind of chart needs a series column."));
    }
    if chart.chart == ChartType::Number && result.rows != 1 {
        return Err(invalid(
            "A single number needs a result with one row. Add up in the query.",
        ));
    }
    if let Some(x) = &chart.x_column_id
        && find(x).is_none()
    {
        return Err(invalid("The chart's x column is not in the result."));
    }
    let y = find(&chart.y_column_id)
        .ok_or_else(|| invalid("The chart's y column is not in the result."))?;
    let numeric = match columns[y].column_type {
        ColumnType::Int | ColumnType::Decimal | ColumnType::Float => true,
        ColumnType::Unknown => sample.is_some_and(|rows| holds_numbers(rows, y)),
        _ => false,
    };
    if !numeric {
        return Err(invalid("The chart's y column must hold numbers."));
    }
    if let Some(series) = &chart.series_column_id
        && find(series).is_none()
    {
        return Err(invalid("The chart's series column is not in the result."));
    }
    if [&chart.title, &chart.measure]
        .iter()
        .any(|text| text.chars().count() > max_text_chars)
    {
        return Err(invalid("The chart's title or description is too long."));
    }
    Ok(())
}

/// At least one number, and nothing but numbers and missing values.
fn holds_numbers(rows: &[Vec<Cell>], column: usize) -> bool {
    let mut found = false;
    for row in rows {
        match row.get(column) {
            Some(Cell::Null) => {}
            Some(Cell::Int { .. } | Cell::Decimal { .. } | Cell::Float { .. }) => found = true,
            _ => return false,
        }
    }
    found
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]
    use super::needs;
    use mirno_contracts::ChartType;
    use std::collections::BTreeMap;

    #[test]
    fn a_chart_needs_the_same_columns_here_and_in_the_window() {
        #[derive(serde::Deserialize)]
        struct Needs {
            x: bool,
            series: String,
        }
        let shared = include_str!("../../../tests/shared/chart-needs.json");
        let shared: BTreeMap<String, Needs> = serde_json::from_str(shared).unwrap();
        for (kind, wanted) in shared {
            let chart: ChartType = serde_json::from_value(kind.into()).unwrap();
            assert_eq!(needs(chart), (wanted.x, wanted.series == "required"));
        }
    }
}
