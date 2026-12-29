//! What a server says about its databases: which of the added ones it no longer has, and which
//! appeared since a person last looked.

use super::ConnRuntime;
use crate::{Service, setup::same_login, util::Guard};
use mirno_contracts::{Dialect, ServiceError};
use mirno_drivers::{DATABASES_MAX, DriverError, Session};
use std::{collections::HashSet, sync::Arc, time::Duration};

/// The databases of a server that a connection can be made for.
pub(crate) struct ServerDatabases {
    pub names: Vec<String>,
    /// False when the server has more than Mirno reads, so a name that is not here may exist.
    is_whole: bool,
}

impl Service {
    /// Asks a server for its databases. Names that a connection would refuse are left out here, so
    /// that nothing is counted which a person cannot find in the list. `None` on an engine that has
    /// no such list.
    pub(crate) async fn list_databases(
        &self,
        dialect: Dialect,
        session: &mut dyn Session,
        timeout: Duration,
    ) -> Result<Option<ServerDatabases>, DriverError> {
        let rules = self.setup.rules();
        Ok(session
            .databases(timeout)
            .await?
            .map(|all| ServerDatabases {
                is_whole: all.len() < DATABASES_MAX,
                names: all
                    .into_iter()
                    .filter(|name| {
                        rules
                            .namespace("database", name, dialect)
                            .is_ok_and(|usable| usable == *name)
                    })
                    .collect(),
            }))
    }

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
        let asked = self.list_databases(rt.seed.dialect, session, timeout);
        if let Ok(Ok(Some(found))) = tokio::time::timeout(timeout, asked).await
            && let Err(error) = self.note_databases(rt, &found).await
        {
            tracing::warn!(code = ?error.code, "the databases of a server could not be compared");
        }
    }

    /// Compares a list with the databases that were added from that server, and returns those that
    /// are new. Only connections with the same login are judged, since another one can see others.
    pub(crate) async fn note_databases(
        &self,
        rt: &ConnRuntime,
        found: &ServerDatabases,
    ) -> Result<Vec<String>, ServiceError> {
        let names = &found.names;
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
                names.clone()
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
        for other in of_server.iter().filter(|other| same_login(rt, other)) {
            let changed = {
                let mut state = other.state.guard();
                let missing = found.is_whole && !names.contains(&other.seed.database);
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

    /// Remembers that a person has seen this list, so nothing on it counts as new any more. What
    /// they saw before stays known: another login may see fewer databases, and one that is made
    /// again is no news. The oldest names go first when there are too many.
    pub(crate) async fn saw_databases(
        &self,
        rt: &ConnRuntime,
        names: &[String],
    ) -> Result<(), ServiceError> {
        let Some(server) = rt.server() else {
            return Ok(());
        };
        let (id, mut seen) = (server.id.clone(), names.to_vec());
        self.db(move |db| {
            db.transaction(|db| {
                let shown: HashSet<String> = seen.iter().cloned().collect();
                let earlier = db.seen_databases(&id)?.unwrap_or_default();
                seen.extend(earlier.into_iter().filter(|name| !shown.contains(name)));
                seen.truncate(DATABASES_MAX);
                db.set_seen_databases(&id, &seen)
            })
        })
        .await?;
        for other in self.connections.all() {
            let same_server = other.server().is_some_and(|s| s.id == server.id);
            // Another login may have news that was not on this list.
            if !same_server || !same_login(rt, &other) {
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
