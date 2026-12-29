//! What the store keeps about a connection, and the fingerprint that shows when it changed.

use super::POLICY_VERSION;
use crate::{ConnectionSeed, restricted::RestrictedColumns};
use mirno_contracts::AgentReads;
use mirno_store::ConnectionRecord;

pub(crate) fn config_fingerprint(seed: &ConnectionSeed) -> String {
    let mut fingerprint = format!(
        "{:?}|{:?}|{:?}|{:?}|{:?}|{}",
        seed.endpoint,
        seed.environment,
        seed.dialect,
        seed.database,
        seed.schema,
        RestrictedColumns::new(&seed.restricted_columns).fingerprint_part(),
    );
    // Only when there is one, so that a connection without it keeps its fingerprint.
    if let Some(login) = &seed.change_login {
        fingerprint.push_str(&format!("|changes:{:?}", login.user));
    }
    if seed.agent_reads != AgentReads::Ask {
        fingerprint.push_str(&format!("|agents:{:?}", seed.agent_reads));
    }
    fingerprint
}

/// The fingerprint of a connection a person added. `epoch` moves when its credentials do.
pub(crate) fn user_fingerprint(
    seed: &ConnectionSeed,
    epoch: u32,
    follows_replaced: bool,
) -> String {
    // Only when it is so, like the parts above.
    let copies = if follows_replaced { "|copies" } else { "" };
    format!("{}|cred:{epoch}{copies}", config_fingerprint(seed))
}

pub(crate) fn record_for(seed: &ConnectionSeed, fingerprint: &str) -> ConnectionRecord {
    ConnectionRecord {
        id: seed.connection_id.clone(),
        project_id: seed.project_id.clone(),
        name: seed.name.clone(),
        environment: seed.environment,
        dialect: seed.dialect,
        revision: 0,
        policy_version: POLICY_VERSION,
        identity_fingerprint: None,
        config_fingerprint: fingerprint.to_owned(),
        endpoint_label: seed.endpoint_label.clone(),
        database: seed.database.clone(),
        schema: seed.schema.clone(),
        snapshot_at: seed.snapshot_at.clone(),
        restricted_columns: seed.restricted_columns.clone(),
        agent_reads: seed.agent_reads,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirno_contracts::{AgentReads, ConnectionId};

    fn seed(restricted: &[(&str, &str)]) -> ConnectionSeed {
        ConnectionSeed {
            connection_id: ConnectionId::from("con"),
            project_id: "prj".into(),
            name: "C".into(),
            environment: mirno_contracts::Environment::Local,
            dialect: mirno_contracts::Dialect::Sqlite,
            endpoint: mirno_drivers::Endpoint::Sqlite {
                path: "c.db".into(),
            },
            credentials: mirno_drivers::Credentials::default(),
            change_login: None,
            endpoint_label: "c.db".into(),
            database: "main".into(),
            schema: None,
            snapshot_at: None,
            restricted_columns: restricted
                .iter()
                .map(|(t, c)| ((*t).to_owned(), (*c).to_owned()))
                .collect(),
            agent_reads: AgentReads::Ask,
        }
    }

    #[test]
    fn restricted_names_with_punctuation_never_share_a_fingerprint() {
        let print = |r: &[(&str, &str)]| config_fingerprint(&seed(r));
        assert_ne!(
            print(&[("accounts.private", "email")]),
            print(&[("accounts", "private.email")])
        );
        assert_ne!(print(&[("a", "b,c.d")]), print(&[("a", "b"), ("c", "d")]));
        // The order they were entered in and their case change nothing.
        assert_eq!(
            print(&[("a", "b"), ("C", "d")]),
            print(&[("c", "D"), ("a", "b")])
        );
    }

    #[test]
    fn what_agents_may_do_is_part_of_the_fingerprint_once_it_was_decided() {
        let print = |agent_reads| {
            config_fingerprint(&ConnectionSeed {
                agent_reads,
                ..seed(&[])
            })
        };
        let [ask, without_asking, never] = [
            AgentReads::Ask,
            AgentReads::WithoutAsking,
            AgentReads::Never,
        ]
        .map(print);
        assert_ne!(ask, without_asking);
        assert_ne!(ask, never);
        assert_ne!(without_asking, never);
        // A connection from before the choice keeps its revision, and its grants with it.
        assert!(!ask.contains("agents"), "{ask}");
    }
}
