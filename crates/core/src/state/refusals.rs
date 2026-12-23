use chrono::{DateTime, TimeDelta, Utc};
use mirno_contracts::{
    AccessRequest, ConnectionId, ErrorCode, GrantAction, ServiceError, TableRef, defaults::Pairing,
};
use std::collections::VecDeque;

struct Refused {
    at: DateTime<Utc>,
    connection: ConnectionId,
    actions: Vec<GrantAction>,
    tables: Vec<TableRef>,
}

impl Refused {
    /// Whether `request` asks for all of it, and maybe more.
    fn is_part_of(&self, request: &AccessRequest) -> bool {
        let every_table = request.tables.is_empty();
        self.connection == request.target.connection_id
            && self.actions.iter().all(|a| request.actions.contains(a))
            && (every_table
                || !self.tables.is_empty()
                    && self.tables.iter().all(|t| request.tables.contains(t)))
    }
}

/// What a person said no to for one paired program, the oldest first. It counts for every
/// connection of the program, so asking again from a new one does not help.
#[derive(Default)]
pub(crate) struct Refusals(VecDeque<Refused>);

impl Refusals {
    pub(crate) fn add(&mut self, request: &AccessRequest, now: DateTime<Utc>, limits: &Pairing) {
        self.forget_old(now, limits);
        self.0.push_back(Refused {
            at: now,
            connection: request.target.connection_id.clone(),
            actions: request.actions.clone(),
            tables: request.tables.clone(),
        });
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
        let reason = if self.0.len() >= limits.refusals_max {
            format!(
                "The person said no to this program {} times in the last {minutes} minutes",
                self.0.len()
            )
        } else if self.0.iter().any(|refused| refused.is_part_of(request)) {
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
        self.0.retain(|refused| now - refused.at < counts);
    }
}
