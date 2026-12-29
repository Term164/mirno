//! What a server says about its databases: which of the added ones it no longer has, and which
//! appeared since a person last looked.

use super::ConnRuntime;
use crate::{Service, setup::same_login, util::Guard};
use mirno_contracts::ServiceError;
use mirno_drivers::{DATABASES_MAX, Session};
use std::{collections::HashSet, sync::Arc, time::Duration};

impl Service {
    /// Asks the server for its databases while its definitions are read. This is only news about
    /// others, so a server that does not answer changes nothing.
    pub(super) async fn look_at_server(
        &self,
        rt: &ConnRuntime,
        session: &mut dyn Session,
        timeout: Duration,
    ) {
        if rt.server().is_none() {
            return;
        }
        if let Ok(Ok(Some(names))) = tokio::time::timeout(timeout, session.databases(timeout)).await
            && let Err(error) = self.note_databases(rt, &names).await
        {
            tracing::warn!(code = ?error.code, "the databases of a server could not be compared");
        }
    }

    /// Compares a list with the databases that were added from that server, and returns those that
    /// are new. Only connections with the same login are judged, since another one can see others.
    pub(crate) async fn note_databases(
        &self,
        rt: &ConnRuntime,
        names: &[String],
    ) -> Result<Vec<String>, ServiceError> {
        let Some(server) = rt.server() else {
            return Ok(Vec::new());
        };
        let of_server: Vec<Arc<ConnRuntime>> = self
            .connections
            .all()
            .into_iter()
            .filter(|other| other.server().is_some_and(|s| s.id == server.id))
            .collect();
        let id = server.id.clone();
        let seen = match self.db(move |db| db.seen_databases(&id)).await? {
            Some(seen) => seen,
            // Nobody has seen a list yet, so nothing in this one is news.
            None => {
                self.saw_databases(rt, names).await?;
                names.to_vec()
            }
        };
        let known: HashSet<&str> = seen
            .iter()
            .map(String::as_str)
            .chain(of_server.iter().map(|other| other.seed.database.as_str()))
            .collect();
        let new: Vec<String> = names
            .iter()
            .filter(|name| !known.contains(name.as_str()))
            .cloned()
            .collect();
        let count = u32::try_from(new.len()).unwrap_or(u32::MAX);
        let is_whole = names.len() < DATABASES_MAX;
        for other in of_server.iter().filter(|other| same_login(rt, other)) {
            let changed = {
                let mut state = other.state.guard();
                let missing = is_whole && !names.contains(&other.seed.database);
                let changed = state.missing != missing || state.new_on_server != count;
                state.missing = missing;
                state.new_on_server = count;
                changed
            };
            if changed {
                self.publish_connection(other).await;
            }
        }
        Ok(new)
    }

    /// Remembers that a person has seen this list, so nothing on it counts as new any more.
    pub(crate) async fn saw_databases(
        &self,
        rt: &ConnRuntime,
        names: &[String],
    ) -> Result<(), ServiceError> {
        let Some(server) = rt.server() else {
            return Ok(());
        };
        let (id, seen) = (server.id.clone(), names.to_vec());
        self.db(move |db| db.set_seen_databases(&id, &seen)).await?;
        for other in self.connections.all() {
            if other.server().is_none_or(|s| s.id != server.id) {
                continue;
            }
            let had_news = std::mem::take(&mut other.state.guard().new_on_server) > 0;
            if had_news {
                self.publish_connection(&other).await;
            }
        }
        Ok(())
    }
}
