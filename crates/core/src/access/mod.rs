//! Who may read what. A grant exists only after the trusted confirmation says yes.

mod grants;
mod requests;

pub(crate) use grants::Ended;

use crate::{
    Service,
    audit::AllowedBy,
    runtime::ConnRuntime,
    state::{Asking, PairedSession, TurnCtx},
};
use mirno_contracts::{Actor, ErrorCode, GrantAction, GrantId, NextAction, ServiceError, TableRef};
use std::sync::Arc;

/// What authorized a call: every grant that contributed, with the scope the engine must enforce.
#[derive(Debug, Clone)]
pub(crate) struct Authorization {
    pub by: AllowedBy,
    /// Row values may reach a model. False when the provider turns out to leave the device and no
    /// grant says it may have them.
    pub may_share_rows: bool,
    /// Row values may reach the host that shows the result.
    pub may_show_in_host: bool,
    /// Tables the engine may read. `None` means the grant covers every table.
    pub tables: Option<Vec<TableRef>>,
    /// Columns the contributing grants deny.
    pub denied_columns: Vec<String>,
    /// The earliest moment a contributing grant ends.
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
    /// The earliest monotonic end of a contributing grant.
    pub deadline: Option<tokio::time::Instant>,
}

impl Authorization {
    /// Every grant that has to stay in force.
    pub(crate) fn grant_ids(&self) -> &[GrantId] {
        match &self.by {
            AllowedBy::Grants(ids) => ids,
            _ => &[],
        }
    }

    pub(crate) fn person() -> Self {
        Self {
            by: AllowedBy::Person,
            may_share_rows: true,
            may_show_in_host: true,
            tables: None,
            denied_columns: Vec::new(),
            expires_at: None,
            deadline: None,
        }
    }
}

/// What somebody wants to do on a connection, before it is known whether a grant allows it.
#[derive(Clone, Copy)]
pub(crate) struct Wanted<'a> {
    pub actor: &'a Actor,
    pub rt: &'a Arc<ConnRuntime>,
    pub actions: &'a [GrantAction],
    pub tables: &'a [TableRef],
    pub columns: &'a [String],
}

/// Whether live grants cover what is wanted.
pub(crate) enum Coverage {
    Covered(Authorization),
    /// A grant is missing or has ended. A person can still be asked for one.
    Missing,
}

/// Who asks: the turn of an agent, or a connection of a paired program.
pub(crate) enum Asker {
    Turn(Arc<TurnCtx>),
    Client(Arc<PairedSession>),
}

impl Asker {
    fn asking(&self) -> &Asking {
        match self {
            Self::Turn(turn) => &turn.asking,
            Self::Client(session) => &session.asking,
        }
    }

    /// The turn whose message shows the question. A program has no message.
    fn turn(&self) -> Option<&TurnCtx> {
        match self {
            Self::Turn(turn) => Some(turn),
            Self::Client(_) => None,
        }
    }
}

impl Service {
    /// `(leaves_device, display name)` for an actor. An external host is assumed to send data off the device.
    pub(crate) fn actor_provider(&self, actor: &Actor) -> (bool, Option<String>) {
        match actor {
            Actor::Person => (false, None),
            Actor::Agent { provider_id, .. } => self
                .providers
                .get(provider_id)
                .map_or((true, None), |(_, p)| (p.leaves_device, Some(p.name))),
            Actor::ExternalClient { name, .. } => (true, Some(name.clone())),
        }
    }

    /// What a person calls the one that asks. An agent the app no longer has keeps its identifier.
    fn asker_name(&self, actor: &Actor) -> String {
        match actor {
            Actor::Person => "Someone".to_owned(),
            Actor::Agent { provider_id, .. } => self
                .actor_provider(actor)
                .1
                .unwrap_or_else(|| provider_id.clone()),
            Actor::ExternalClient { name, .. } => name.clone(),
        }
    }

    fn required_actions(&self, actor: &Actor, base: &[GrantAction]) -> Vec<GrantAction> {
        let mut actions = base.to_vec();
        if self.actor_provider(actor).0 {
            actions.push(GrantAction::ShareWithProvider);
        }
        if matches!(actor, Actor::ExternalClient { .. }) && base.contains(&GrantAction::RunQuery) {
            actions.push(GrantAction::ShowInHost);
        }
        actions
    }

    /// Whether live grants already cover what is wanted. Nobody is asked. A person needs none.
    pub(crate) async fn coverage(&self, wanted: Wanted<'_>) -> Result<Coverage, ServiceError> {
        if matches!(wanted.actor, Actor::Person) {
            return Ok(Coverage::Covered(Authorization::person()));
        }
        let actions = self.required_actions(wanted.actor, wanted.actions);
        self.check_grants(Wanted {
            actions: &actions,
            ..wanted
        })
        .await
    }

    /// Resolves what authorizes an actor, asking a person once when a grant is missing.
    pub(crate) async fn authorize_actor(
        self: &Arc<Self>,
        wanted: Wanted<'_>,
        purpose: &str,
    ) -> Result<Authorization, ServiceError> {
        match self.coverage(wanted).await? {
            Coverage::Covered(auth) => Ok(auth),
            Coverage::Missing => self.ask_until_covered(wanted, purpose).await,
        }
    }

    /// Asks a person for what `coverage` found missing, and checks the grants again.
    pub(crate) async fn ask_until_covered(
        self: &Arc<Self>,
        wanted: Wanted<'_>,
        purpose: &str,
    ) -> Result<Authorization, ServiceError> {
        if wanted.tables.is_empty() {
            // Nothing is named, so nothing can be asked for. An all-tables grant is only ever made
            // on purpose, never because a statement happened to name no table.
            return Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "This query names no table, so there is nothing to ask access for. Run a query on a named table first, then try again.",
            )
            .with_action(NextAction::RequestAccess));
        }
        let actions = self.required_actions(wanted.actor, wanted.actions);
        let wanted = Wanted {
            actions: &actions,
            ..wanted
        };
        self.request_access(wanted, purpose).await?;
        match self.check_grants(wanted).await? {
            Coverage::Covered(auth) => Ok(auth),
            Coverage::Missing => Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "Access to this database was not granted.",
            )),
        }
    }

    pub(crate) fn turn_for(&self, actor: &Actor) -> Option<Arc<TurnCtx>> {
        self.turns.get(actor.thread_id()?)
    }

    fn asker(&self, actor: &Actor) -> Result<Option<Asker>, ServiceError> {
        Ok(match self.client_session(actor)? {
            Some(session) => Some(Asker::Client(session)),
            None => self.turn_for(actor).map(Asker::Turn),
        })
    }
}
