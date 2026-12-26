//! The tools of the running app, reached over its private link.
//!
//! There are two ways in. Mirno gives a program that it starts a key in the environment, for one
//! connection. A program that a person paired starts this server with the path of its key file.
//! Either key decides who is calling and what it may see. This side only passes calls on.

use crate::{source::Source, view};
use async_trait::async_trait;
use mirno_contracts::{ErrorCode, ServiceError, ToolCall, defaults, tool_definitions};
use mirno_link::{Client, ConnectError, KEY_VARIABLE, KeyFile, SOCKET_VARIABLE};
use serde_json::{Map, Value};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::Mutex;

#[derive(Debug)]
pub struct Linked {
    way: Way,
}

#[derive(Debug)]
enum Way {
    /// The key opens one connection, so it is made at the start and never again.
    Started(Result<Arc<Client>, ServiceError>),
    /// Nothing started this server with a key. Every call says that Mirno is not running.
    Closed,
    /// Mirno can be opened later than the host, or closed and opened again, so the connection is
    /// made when a call needs one.
    Paired {
        ticket: PathBuf,
        client: Mutex<Option<Arc<Client>>>,
    },
}

fn unpaired() -> ServiceError {
    ServiceError::new(
        ErrorCode::NotPaired,
        "This program is not paired with Mirno. Pair it in Mirno's settings.",
    )
}

async fn connect(socket: &Path, key: &str) -> Result<Arc<Client>, ServiceError> {
    match Client::connect(socket, key, defaults()).await {
        Ok(client) => Ok(Arc::new(client)),
        Err(ConnectError::Refused(error)) if error.code == ErrorCode::NotPaired => Err(unpaired()),
        Err(ConnectError::Refused(error)) => Err(error),
        Err(ConnectError::NotRunning) => Err(ServiceError::app_not_running()),
    }
}

async fn connect_with(ticket: &Path) -> Result<Arc<Client>, ServiceError> {
    let ticket = KeyFile::read(ticket).map_err(|error| {
        tracing::warn!(kind = %error.kind(), "the key file cannot be read");
        match error.kind() {
            io::ErrorKind::NotFound => unpaired(),
            _ => ServiceError::new(
                ErrorCode::NotPaired,
                "The key file of this program cannot be read. Pair it again in Mirno's settings.",
            ),
        }
    })?;
    connect(&ticket.socket, ticket.key.expose()).await
}

impl Linked {
    /// The way in for a server that Mirno started, or one that no key was given to.
    pub async fn from_environment() -> Self {
        let way = match (
            std::env::var_os(SOCKET_VARIABLE),
            std::env::var(KEY_VARIABLE),
        ) {
            (Some(socket), Ok(key)) => {
                let client = connect(&PathBuf::from(socket), &key).await;
                if let Err(error) = &client {
                    tracing::warn!(code = ?error.code, "no link to Mirno");
                }
                Way::Started(client)
            }
            _ => Way::Closed,
        };
        Self { way }
    }

    /// For a program a person paired. `ticket` is its key file.
    #[must_use]
    pub fn paired(ticket: PathBuf) -> Self {
        Self {
            way: Way::Paired {
                ticket,
                client: Mutex::default(),
            },
        }
    }

    /// A call that was under way when Mirno closed is not made again. Only the next one gets a new
    /// connection.
    async fn client(&self) -> Result<Arc<Client>, ServiceError> {
        match &self.way {
            Way::Closed => Err(ServiceError::app_not_running()),
            Way::Started(client) => client.clone(),
            Way::Paired { ticket, client } => {
                let mut client = client.lock().await;
                if let Some(open) = client.as_ref().filter(|client| client.is_open()) {
                    return Ok(Arc::clone(open));
                }
                let new = connect_with(ticket).await?;
                *client = Some(Arc::clone(&new));
                Ok(new)
            }
        }
    }

    async fn answer(
        &self,
        name: &str,
        arguments: Option<&Map<String, Value>>,
    ) -> Result<Value, ServiceError> {
        if name == view::READ_VIEW {
            let request = view::request(arguments)?;
            let page = self.client().await?.view(request).await?;
            return Ok(view::page(&page));
        }
        let call = ToolCall::from_parts(name, arguments)?;
        let answer = self.client().await?.call(call).await?;
        Ok(view::answer(&answer.text, answer.ticket.as_ref()))
    }
}

#[async_trait]
impl Source for Linked {
    fn instructions(&self) -> &'static str {
        match self.way {
            Way::Closed => "Mirno tools need the Mirno desktop app. Open Mirno, then try again.",
            Way::Started(_) => "Mirno gives you databases a person chose. Call list_targets first.",
            Way::Paired { .. } => {
                "Mirno gives you databases a person chose. Call list_targets first. The first read \
                 of a table waits until the person allows it in the Mirno window. If a call runs \
                 out of time, ask them to answer there, then make the call again."
            }
        }
    }

    /// Mirno shows the results of the agents that it starts itself.
    fn has_view(&self) -> bool {
        matches!(self.way, Way::Paired { .. } | Way::Closed)
    }

    fn definitions(&self) -> Vec<Value> {
        view::tool_list(tool_definitions(), self.has_view())
    }

    async fn call(&self, name: &str, arguments: Option<&Map<String, Value>>) -> Option<Value> {
        if !self.definitions().iter().any(|tool| tool["name"] == name) {
            return None;
        }
        let answer = self.answer(name, arguments).await;
        Some(answer.unwrap_or_else(|error| view::error_result(&error)))
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    const NAMING: &str = "suggest_area_names";

    #[tokio::test]
    async fn without_the_app_every_tool_says_so() {
        let linked = Linked {
            way: Way::Started(Err(ServiceError::new(
                ErrorCode::AppNotRunning,
                "Mirno is not running.",
            ))),
        };
        let out = linked.call("list_targets", None).await.unwrap();
        assert_eq!(out["isError"], true);
        for name in ["approve_change", view::READ_VIEW] {
            assert!(linked.call(name, None).await.is_none(), "{name}");
        }
        let names = |linked: &Linked| linked.definitions().iter().any(|t| t["name"] == NAMING);
        assert!(names(&linked), "an agent in a conversation has it");
        let closed = Linked { way: Way::Closed };
        assert!(!names(&closed), "a paired program has no map");
        assert!(closed.call(NAMING, None).await.is_none());
        assert!(linked.definitions().iter().all(|t| t["_meta"].is_null()));
    }

    #[tokio::test]
    async fn closed_every_tool_is_app_not_running_and_the_list_is_the_same() {
        let closed = Linked { way: Way::Closed };
        let offered = tool_definitions().iter().filter(|t| !t.conversation_only);
        for tool in offered {
            let out = closed.call(&tool.name, None).await.unwrap();
            let code = &out["structuredContent"]["error"]["code"];
            // A call that is wrong in itself is refused before the app is asked.
            assert!(
                code == "APP_NOT_RUNNING" || code == "INVALID_REQUEST",
                "{}",
                tool.name
            );
        }
        let out = closed.call("list_targets", None).await.unwrap();
        assert_eq!(out["structuredContent"]["error"]["code"], "APP_NOT_RUNNING");
        let paired = Linked::paired(PathBuf::from("no-such-file.json"));
        assert_eq!(closed.definitions(), paired.definitions());
        let show = closed.definitions();
        let show = show.iter().find(|tool| tool["name"] == "show_result");
        assert_eq!(show.unwrap()["annotations"]["readOnlyHint"], false);
    }

    #[tokio::test]
    async fn without_a_usable_key_file_a_program_is_not_paired() {
        let text = std::env::current_exe().unwrap();
        for ticket in [PathBuf::from("no-such-file.json"), text] {
            let linked = Linked::paired(ticket);
            let out = linked.call("list_targets", None).await.unwrap();
            assert_eq!(out["structuredContent"]["error"]["code"], "NOT_PAIRED");
        }
    }
}
