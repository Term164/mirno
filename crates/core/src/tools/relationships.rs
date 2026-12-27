//! How tables connect through their foreign keys. It is worked out from the definitions, and only
//! from those the caller may see. No row is read.

use super::{Done, plural, schema::redact};
use crate::rows::points_at;
use crate::{
    Service,
    runtime::ConnRuntime,
    state::TurnCtx,
    util::{quote, untrusted},
};
use mirno_contracts::{
    Actor, CatalogTable, ConnectionId, ErrorCode, GrantAction, MessagePart, ServiceError, TableRef,
    ToolOutput, ToolView,
};
use std::sync::Arc;

/// A foreign key between two of the tables, as positions in their list.
struct Link<'a> {
    from: usize,
    to: usize,
    columns: &'a [String],
    referenced: &'a [String],
}

fn links<'a>(rt: &ConnRuntime, tables: &'a [CatalogTable]) -> Vec<Link<'a>> {
    let names: Vec<TableRef> = tables.iter().map(CatalogTable::reference).collect();
    let mut found = Vec::new();
    for (from, table) in tables.iter().enumerate() {
        for key in &table.foreign_keys {
            if let Some(to) = names.iter().position(|to| points_at(rt, table, key, to)) {
                found.push(Link {
                    from,
                    to,
                    columns: &key.columns,
                    referenced: &key.referenced_columns,
                });
            }
        }
    }
    found
}

/// Which tables the map holds: the ones asked for and the ones next to them, or all of them.
fn chosen(count: usize, asked: &[usize], links: &[Link<'_>], most: usize) -> Vec<usize> {
    if asked.is_empty() {
        return (0..count).take(most).collect();
    }
    let mut found = asked.to_vec();
    for link in links {
        for (here, there) in [(link.from, link.to), (link.to, link.from)] {
            if asked.contains(&here) && !found.contains(&there) {
                found.push(there);
            }
        }
    }
    found.truncate(most);
    found
}

fn text(tables: &[CatalogTable], drawn: &[usize], links: &[Link<'_>]) -> String {
    let name = |at: usize| format!("{}.{}", quote(&tables[at].schema), quote(&tables[at].name));
    let columns = |names: &[String]| {
        names
            .iter()
            .map(|name| quote(name))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut lines: Vec<String> = links
        .iter()
        .filter(|link| drawn.contains(&link.from) && drawn.contains(&link.to))
        .map(|link| {
            format!(
                "{} ({}) references {} ({})",
                name(link.from),
                columns(link.columns),
                name(link.to),
                columns(link.referenced)
            )
        })
        .collect();
    let alone: Vec<String> = drawn
        .iter()
        .filter(|at| !links.iter().any(|l| l.from == **at || l.to == **at))
        .map(|at| name(*at))
        .collect();
    if !alone.is_empty() {
        lines.push(format!("No foreign key: {}", alone.join(", ")));
    }
    lines.join("\n")
}

impl Service {
    pub(super) async fn show_relationships(
        self: &Arc<Self>,
        actor: &Actor,
        turn: Option<&TurnCtx>,
        connection: &ConnectionId,
        asked: &[TableRef],
    ) -> Result<Done, ServiceError> {
        let rt = self.scoped_runtime(actor, connection).await?;
        let catalog = self.catalog(&rt, false).await?;
        let candidates: Vec<TableRef> =
            catalog.tables.iter().map(CatalogTable::reference).collect();
        let asked: Vec<TableRef> = asked
            .iter()
            .map(|table| rt.known_as(table, &candidates))
            .collect();
        self.ask_for_missing(actor, &rt, &asked).await?;
        let allowed = self.some_definitions(actor, &rt, &candidates).await?;
        let mut visible: Vec<CatalogTable> = catalog
            .tables
            .iter()
            .filter_map(|table| {
                let own = table.reference();
                let (_, auth) = allowed.iter().find(|(name, _)| *name == own)?;
                Some(redact(&rt, table, &allowed, auth))
            })
            .collect();
        let mut starts = Vec::with_capacity(asked.len());
        for table in &asked {
            // A table the grants hide and one that does not exist get the same answer.
            let at = visible
                .iter()
                .position(|known| known.reference() == *table)
                .ok_or_else(|| {
                    ServiceError::new(
                        ErrorCode::NotFound,
                        format!(
                            "No table definition named {} is available to you.",
                            table.name
                        ),
                    )
                })?;
            if !starts.contains(&at) {
                starts.push(at);
            }
        }
        let links = links(&rt, &visible);
        let drawn = chosen(visible.len(), &starts, &links, self.limits.map_tables_max);
        let left_out = if starts.is_empty() && drawn.len() < visible.len() {
            format!(
                " It holds the first {} of {} tables. Name tables to see others.",
                drawn.len(),
                visible.len()
            )
        } else {
            String::new()
        };
        let body = untrusted(&text(&visible, &drawn, &links));
        let mut keep = 0..visible.len();
        visible.retain(|_| keep.next().is_some_and(|at| drawn.contains(&at)));
        let shown = if let Some(turn) = turn {
            self.push_part(
                turn,
                MessagePart::Map {
                    connection_id: connection.clone(),
                    asked: asked.clone(),
                    tables: visible.iter().map(CatalogTable::reference).collect(),
                },
            )
            .await;
            "The person sees the map."
        } else {
            "The map itself is only drawn in Mirno."
        };
        Ok(Done {
            summary: format!(
                "Showed how {}",
                plural(visible.len(), "table connects", "tables connect")
            ),
            detail: Some(
                asked
                    .iter()
                    .map(|t| t.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            )
            .filter(|names| !names.is_empty()),
            output: ToolOutput {
                text: format!(
                    "{shown}{left_out} Foreign keys as of {}:\n{body}",
                    catalog.indexed_at
                ),
                view: Some(ToolView::Tables {
                    tables: visible,
                    indexed_at: catalog.indexed_at,
                }),
                ticket: None,
            },
        })
    }

    /// Asks a person once for the tables that no grant covers yet.
    async fn ask_for_missing(
        self: &Arc<Self>,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
        asked: &[TableRef],
    ) -> Result<(), ServiceError> {
        const READ: &[GrantAction] = &[GrantAction::ReadMetadata];
        let covered = self.authorized_tables(actor, rt, READ, asked).await?;
        let missing: Vec<TableRef> = asked
            .iter()
            .filter(|table| !covered.iter().any(|(known, _)| known == *table))
            .cloned()
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        self.ask_access(actor, rt, READ, &missing, "show how tables connect")
            .await?;
        Ok(())
    }
}
