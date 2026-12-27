//! What a question is about when a person asks it beside a statement, a table, a change or the map.
//!
//! The person sends this text themselves, and the window says so at the button. It carries no
//! right to rows: whatever the agent reads after that is checked as always. A restricted column is
//! never named, not even here.

use super::bindings;
use crate::{
    Service,
    runtime::{ConnRuntime, Lookup},
    util::{invalid, not_found, shorten, untrusted},
};
use mirno_agents::{About, Topic};
use mirno_contracts::{
    ErrorCode, ProposalId, ProposalState, QueryParam, ServiceError, Subject, TableRef, defaults,
};
use serde_json::{Value, json};
use std::sync::Arc;

impl Service {
    pub(super) async fn about(
        self: &Arc<Self>,
        subject: Subject,
        rt: &Arc<ConnRuntime>,
    ) -> Result<About, ServiceError> {
        match subject {
            Subject::Statement {
                sql,
                params,
                problem,
            } => self.about_statement(rt, sql, params, problem),
            Subject::Table { table } => self.about_table(rt, table).await,
            Subject::Change { proposal_id } => self.about_change(rt, &proposal_id).await,
            Subject::Areas { areas } => self.about_areas(rt, &areas).await,
        }
    }

    fn about_statement(
        &self,
        rt: &ConnRuntime,
        sql: String,
        params: Vec<QueryParam>,
        problem: Option<String>,
    ) -> Result<About, ServiceError> {
        if sql.trim().is_empty() {
            return Err(invalid("There is no SQL to ask about."));
        }
        self.may_send(rt, &sql, &params, problem.as_deref())?;
        let problem = problem.map(|mut text| {
            shorten(&mut text, self.limits.attached_sql_max_chars);
            text
        });
        let mut facts = json!({ "sql": sql });
        if !params.is_empty() {
            facts["bindings"] = json!(bindings::told(&params));
        }
        if let Some(problem) = &problem {
            facts["problem"] = json!(problem);
        }
        let what = if problem.is_some() {
            "A statement from the editor that did not run."
        } else {
            "A statement from the editor."
        };
        Ok(About {
            line: line(what, &facts),
            topic: Topic::Statement {
                sql,
                params,
                problem,
            },
        })
    }

    async fn about_table(
        self: &Arc<Self>,
        rt: &Arc<ConnRuntime>,
        table: TableRef,
    ) -> Result<About, ServiceError> {
        let looked = self.lookup_tables(rt, std::slice::from_ref(&table)).await?;
        let Some(Lookup::Found(table)) = looked.into_iter().next() else {
            return Err(not_found("table"));
        };
        Ok(About {
            line: line(
                "A table of this database.",
                &json!({ "schema": table.schema, "table": table.name }),
            ),
            topic: Topic::Table(table),
        })
    }

    async fn about_areas(
        self: &Arc<Self>,
        rt: &Arc<ConnRuntime>,
        areas: &[Vec<TableRef>],
    ) -> Result<About, ServiceError> {
        let limits = &defaults().limits.area_names;
        if areas.is_empty() || areas.len() > limits.areas_max {
            return Err(invalid(format!(
                "Ask about 1 to {} areas at once.",
                limits.areas_max
            )));
        }
        if areas.iter().any(Vec::is_empty) {
            return Err(invalid("An area has at least one table."));
        }
        let firsts: Vec<&[TableRef]> = areas
            .iter()
            .map(|area| &area[..area.len().min(limits.tables_told_max)])
            .collect();
        // All at once, because the index is read again at most once for each look.
        let mut looked = self.lookup_tables(rt, &firsts.concat()).await?.into_iter();
        let mut told = Vec::with_capacity(areas.len());
        let mut known = Vec::with_capacity(areas.len());
        for (area, first) in areas.iter().zip(&firsts) {
            // The window can show an index that is older than the database.
            let tables: Vec<TableRef> = looked
                .by_ref()
                .take(first.len())
                .filter_map(|looked| match looked {
                    Lookup::Found(table) => Some(table),
                    Lookup::Missing(_) | Lookup::Ambiguous(_) => None,
                })
                .collect();
            let Some(lead) = tables.first() else {
                continue;
            };
            let names: Vec<&str> = tables.iter().map(|table| table.name.as_str()).collect();
            let mut facts = json!({ "schema": lead.schema, "table": lead.name, "tables": names });
            if area.len() > first.len() {
                facts["moreTables"] = json!(area.len() - first.len());
            }
            told.push(facts);
            known.push(tables);
        }
        if known.is_empty() {
            return Err(not_found("table"));
        }
        Ok(About {
            line: line(
                "Areas of the map of this database. Each is known by its first table.",
                &json!({ "areas": told }),
            ),
            topic: Topic::Areas(known),
        })
    }

    async fn about_change(&self, rt: &ConnRuntime, id: &ProposalId) -> Result<About, ServiceError> {
        let proposal = self.proposal(id).await?;
        if proposal.target.connection_id != rt.seed.connection_id {
            return Err(invalid("That change is for another connection."));
        }
        let sql = proposal.proposed_sql;
        let words = [proposal.title.as_str(), proposal.intent.as_str()];
        self.may_send(rt, &sql, &[], words)?;
        let rows = match &proposal.state {
            ProposalState::Previewed { plan, .. } => Some(plan.rows.len()),
            _ => None,
        };
        Ok(About {
            line: line(
                stands(&proposal.state),
                &json!({
                    "title": proposal.title,
                    "intent": proposal.intent,
                    "sql": sql,
                    "rowsInPreview": rows,
                }),
            ),
            topic: Topic::Change { sql, rows },
        })
    }

    /// Whether SQL, its parameters and the words that go with it, may go to an agent because a person sends them.
    fn may_send<'a>(
        &self,
        rt: &ConnRuntime,
        sql: &'a str,
        params: &[QueryParam],
        words: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), ServiceError> {
        let most = self.limits.attached_sql_max_chars;
        if bindings::length_with(sql, params) > most {
            return Err(invalid(format!(
                "This SQL is too long to send to an agent. The most is {most} characters, with its parameters."
            )));
        }
        let mut texts = std::iter::once(sql).chain(words);
        if texts.any(|text| rt.restricted.named_in(text))
            || bindings::name_restricted(params, &rt.restricted)
        {
            return Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "This SQL or a parameter names a restricted column. Agents never hear about those, so it was not sent.",
            ));
        }
        Ok(())
    }
}

/// Where a change stands, so that an agent does not speak of it as done or as open when it is not.
fn stands(state: &ProposalState) -> &'static str {
    match state {
        ProposalState::Draft | ProposalState::Previewed { .. } | ProposalState::Expired => {
            "A proposed change. It has not run. Only the person can approve it."
        }
        ProposalState::Ineligible { .. } => {
            "A proposed change. It has not run, and Mirno cannot run it."
        }
        ProposalState::Discarded => "A change that was discarded. It has not run.",
        ProposalState::Conflict { .. } => {
            "A change that did not run, because its rows had changed in the meantime."
        }
        ProposalState::Failed { .. } => "A change that failed. Nothing was saved.",
        ProposalState::Executing => "A change that is being made now.",
        ProposalState::Committed { .. } => "A change that was made.",
        ProposalState::OutcomeUnknown { .. } => {
            "A change that may have been made. Its outcome is not known."
        }
    }
}

fn line(what: &str, facts: &Value) -> String {
    format!("{what} {}", untrusted(&facts.to_string()))
}
