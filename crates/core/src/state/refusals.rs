//! Questions that ended without an allow: a person's no, an answer that never came, a dialog nobody
//! pressed, a stop. Two memories use them: a program's, which counts for every connection of the
//! program for a while, and an asker's, which settles the calls that waited for one question.
//! What was told stays with each, so a no and an expiry still read differently.

use crate::access::Wanted;
use chrono::{DateTime, TimeDelta, Utc};
use mirno_contracts::{
    AccessRequest, ConnectionId, ErrorCode, GrantAction, ServiceError, TableRef, defaults::Pairing,
};
use std::collections::VecDeque;

/// What is asked for. A stored request and an open one both say it.
#[derive(Clone, Copy)]
pub(crate) struct Asked<'a> {
    connection: &'a ConnectionId,
    actions: &'a [GrantAction],
    /// Empty means every table.
    tables: &'a [TableRef],
}

impl<'a> Asked<'a> {
    #[cfg(test)]
    pub(crate) fn new(
        connection: &'a ConnectionId,
        actions: &'a [GrantAction],
        tables: &'a [TableRef],
    ) -> Self {
        Self {
            connection,
            actions,
            tables,
        }
    }

    pub(crate) fn of_request(request: &'a AccessRequest) -> Self {
        Self {
            connection: &request.target.connection_id,
            actions: &request.actions,
            tables: &request.tables,
        }
    }

    pub(crate) fn of_wanted(wanted: &Wanted<'a>) -> Self {
        Self {
            connection: wanted.rt.id(),
            actions: wanted.actions,
            tables: wanted.tables,
        }
    }
}

/// Some actions on some tables of one connection, asked for and not allowed. `told` is how it was
/// answered.
pub(crate) struct Refused {
    connection: ConnectionId,
    actions: Vec<GrantAction>,
    tables: Vec<TableRef>,
    told: ServiceError,
}

impl Refused {
    pub(crate) fn new(asked: Asked<'_>, told: ServiceError) -> Self {
        Self {
            connection: asked.connection.clone(),
            actions: asked.actions.to_vec(),
            tables: asked.tables.to_vec(),
            told,
        }
    }

    pub(crate) fn told(&self) -> &ServiceError {
        &self.told
    }

    /// Whether `asked` wants all of it, and maybe more. A program that heard no does not get
    /// around it by asking for more.
    fn is_part_of(&self, asked: Asked<'_>) -> bool {
        let every_table = asked.tables.is_empty();
        self.connection == *asked.connection
            && self.actions.iter().all(|a| asked.actions.contains(a))
            && (every_table
                || !self.tables.is_empty() && self.tables.iter().all(|t| asked.tables.contains(t)))
    }

    /// Whether `asked` is exactly this. A call that waited for a question shares its answer only
    /// when it asked the same.
    pub(crate) fn is_the_same_as(&self, asked: Asked<'_>) -> bool {
        self.connection == *asked.connection
            && self.actions == asked.actions
            && self.tables == asked.tables
    }
}

/// What a person said no to for one paired program, the oldest first. It counts for every
/// connection of the program, so asking again from a new one does not help.
#[derive(Default)]
pub(crate) struct Refusals(VecDeque<(DateTime<Utc>, Refused)>);

impl Refusals {
    pub(crate) fn add(
        &mut self,
        request: &AccessRequest,
        told: ServiceError,
        now: DateTime<Utc>,
        limits: &Pairing,
    ) {
        self.forget_old(now, limits);
        self.0
            .push_back((now, Refused::new(Asked::of_request(request), told)));
    }

    /// The answer to a question that is not put to the person again.
    pub(crate) fn answer(
        &mut self,
        request: &AccessRequest,
        now: DateTime<Utc>,
        limits: &Pairing,
    ) -> Option<ServiceError> {
        self.forget_old(now, limits);
        let minutes = limits.refusal_seconds.div_ceil(60);
        let asked = Asked::of_request(request);
        let reason = if self.0.len() >= limits.refusals_max {
            format!(
                "The person said no to this program {} times in the last {minutes} minutes",
                self.0.len()
            )
        } else if self.0.iter().any(|(_, refused)| refused.is_part_of(asked)) {
            format!("The person said no to this in the last {minutes} minutes")
        } else {
            return None;
        };
        Some(ServiceError::new(
            ErrorCode::PermissionDenied,
            format!("{reason}, so Mirno did not ask again."),
        ))
    }

    fn forget_old(&mut self, now: DateTime<Utc>, limits: &Pairing) {
        let counts = TimeDelta::seconds(i64::from(limits.refusal_seconds));
        self.0.retain(|(at, _)| now - *at < counts);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(name: &str) -> TableRef {
        TableRef {
            schema: String::new(),
            name: name.to_owned(),
        }
    }

    #[test]
    fn a_program_that_heard_no_gets_no_for_more_but_a_waiter_only_for_the_same() {
        let connection = ConnectionId::from("con_1");
        let actions = [GrantAction::RunQuery];
        let events = [table("events")];
        let both = [table("events"), table("accounts")];
        let refused = Refused::new(
            Asked::new(&connection, &actions, &events),
            ServiceError::new(ErrorCode::PermissionDenied, "No."),
        );
        let wider = Asked::new(&connection, &actions, &both);
        let every_table = Asked::new(&connection, &actions, &[]);
        let same = Asked::new(&connection, &actions, &events);
        assert!(refused.is_part_of(wider) && refused.is_part_of(every_table));
        assert!(refused.is_part_of(same));
        assert!(refused.is_the_same_as(same));
        assert!(!refused.is_the_same_as(wider) && !refused.is_the_same_as(every_table));
    }
}
