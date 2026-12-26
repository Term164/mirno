//! Names an agent suggests for areas of the map. They only stand in its message. A person takes
//! them over, or does not.

use super::{Done, plural};
use crate::{
    Service,
    state::TurnCtx,
    util::{invalid, is_unsafe_char},
};
use mirno_contracts::{
    Actor, AreaName, CatalogTable, ConnectionId, ErrorCode, MessagePart, ServiceError, TableRef,
    ToolOutput, defaults,
};
use std::sync::Arc;

/// An agent's name as people see it: on one line, without hidden characters, and not too long.
fn tidy(name: &str) -> String {
    let words = name.split_whitespace().collect::<Vec<_>>().join(" ");
    words
        .chars()
        .filter(|c| !is_unsafe_char(*c))
        .take(defaults().limits.area_names.name_max_chars)
        .collect::<String>()
        .trim()
        .to_owned()
}

impl Service {
    pub(super) async fn suggest_area_names(
        self: &Arc<Self>,
        actor: &Actor,
        turn: Option<&TurnCtx>,
        connection: &ConnectionId,
        names: Vec<AreaName>,
    ) -> Result<Done, ServiceError> {
        let rt = self.scoped_runtime(actor, connection).await?;
        let Some(turn) = turn else {
            return Err(ServiceError::new(
                ErrorCode::CapabilityDisabled,
                "Names for areas can only be suggested in a conversation in Mirno.",
            ));
        };
        let most = defaults().limits.area_names.areas_max;
        if names.len() > most {
            return Err(invalid(format!("Suggest up to {most} names at once.")));
        }
        let catalog = self.catalog(&rt, false).await?;
        let tables: Vec<TableRef> = catalog.tables.iter().map(CatalogTable::reference).collect();
        // A table that is not known is not told to the agent. The window has no area for it.
        let names: Vec<AreaName> = names
            .iter()
            .map(|given| AreaName {
                table: rt.known_as(&given.table, &tables),
                name: tidy(&given.name),
            })
            .filter(|given| !given.name.is_empty())
            .collect();
        if names.is_empty() {
            return Err(invalid("Give at least one name for an area."));
        }
        let count = names.len();
        self.push_part(
            turn,
            MessagePart::AreaNames {
                connection_id: connection.clone(),
                names,
            },
        )
        .await;
        Ok(Done {
            summary: format!("Suggested {}", plural(count, "name", "names")),
            detail: None,
            output: ToolOutput {
                text:
                    "The person sees the names and decides whether to use them. Nothing is changed."
                        .to_owned(),
                view: None,
                ticket: None,
            },
        })
    }
}
