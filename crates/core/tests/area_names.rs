//! Names for the areas of a map: a person gives them, and an agent can only suggest some.
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::*;
use mirno_agents::{About, Prompt, Topic};
use mirno_contracts::*;
use std::sync::{Arc, Mutex};

fn table(name: &str) -> TableRef {
    TableRef {
        schema: "main".into(),
        name: name.into(),
    }
}

fn named(table_name: &str, name: &str) -> AreaName {
    AreaName {
        table: table(table_name),
        name: name.into(),
    }
}

async fn give(h: &Harness, names: Vec<AreaName>) -> Result<Vec<AreaName>, ServiceError> {
    let request = Request::NameAreas {
        connection_id: LOCAL.into(),
        names,
    };
    match h.req(request).await? {
        Response::NameAreas { names } => Ok(names),
        other => panic!("{other:?}"),
    }
}

async fn kept(h: &Harness, connection: &str) -> Vec<AreaName> {
    let request = Request::GetAreaNames {
        connection_id: connection.into(),
    };
    match h.req(request).await.unwrap() {
        Response::GetAreaNames { names } => names,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_name_replaces_the_one_before_and_an_empty_one_removes_it() {
    let h = Harness::new().await;
    assert!(kept(&h, LOCAL).await.is_empty());
    let both = give(
        &h,
        vec![named("accounts", " People "), named("events", "Log")],
    )
    .await;
    assert_eq!(
        both.unwrap(),
        [named("accounts", "People"), named("events", "Log")]
    );
    let left = give(
        &h,
        vec![named("accounts", "Customers"), named("events", " ")],
    )
    .await;
    assert_eq!(left.unwrap(), [named("accounts", "Customers")]);
    assert_eq!(kept(&h, LOCAL).await, [named("accounts", "Customers")]);
    assert!(
        kept(&h, SANDBOX).await.is_empty(),
        "each connection has its own"
    );
}

#[tokio::test]
async fn names_have_limits() {
    let h = Harness::new().await;
    let limits = &defaults().limits.area_names;
    let long = "a".repeat(limits.name_max_chars + 1);
    for wrong in [long.as_str(), "Sales\u{202E}"] {
        let error = give(&h, vec![named("accounts", wrong)]).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{wrong}");
    }
    let many = (0..=limits.kept_max)
        .map(|at| named(&format!("t{at}"), "Name"))
        .collect();
    let error = give(&h, many).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    assert!(kept(&h, LOCAL).await.is_empty());
}

/// Asks about areas and lets the agent call a tool. Returns what the agent was told, what its call
/// gave, and the parts of its message.
async fn ask(
    h: &mut Harness,
    areas: Vec<Vec<TableRef>>,
    suggested: Vec<AreaName>,
) -> Result<(About, Result<String, ServiceError>, Vec<MessagePart>), ServiceError> {
    let seen = Arc::new(Mutex::new(None));
    let sink = Arc::clone(&seen);
    *h.provider.script.lock().unwrap() = script(move |prompt: Prompt, host, _, _| {
        let (sink, names) = (Arc::clone(&sink), suggested.clone());
        Box::pin(async move {
            let call = ToolCall::SuggestAreaNames {
                connection_id: LOCAL.into(),
                names,
            };
            let answer = host.call(call).await.map(|output| output.text);
            *sink.lock().unwrap() = Some((prompt.about.unwrap(), answer));
            Ok(TurnOutcome::Completed)
        })
    });
    let thread_id = h.thread().await;
    h.req(Request::SendPrompt {
        thread_id: thread_id.clone(),
        connection_id: LOCAL.into(),
        provider_id: PROVIDER.into(),
        model: None,
        effort: None,
        text: "Suggest names".into(),
        summary: None,
        attachments: vec![],
        about: Some(Subject::Areas { areas }),
    })
    .await?;
    wait_turn_finished(&mut h.rx).await;
    let Response::GetThread { thread } = h.req(Request::GetThread { thread_id }).await.unwrap()
    else {
        panic!()
    };
    let (about, answer) = seen.lock().unwrap().take().unwrap();
    let parts = thread.messages.last().unwrap().parts.clone();
    Ok((about, answer, parts))
}

fn suggestion(parts: &[MessagePart]) -> Option<&Vec<AreaName>> {
    parts.iter().find_map(|part| match part {
        MessagePart::AreaNames { names, .. } => Some(names),
        _ => None,
    })
}

#[tokio::test]
async fn an_agent_suggests_names_and_none_is_kept() {
    let mut h = Harness::new().await;
    let without_schema = AreaName {
        table: TableRef {
            schema: String::new(),
            name: "accounts".into(),
        },
        name: " People\u{202E}\n".into(),
    };
    let areas = vec![vec![table("accounts")]];
    let (about, answer, parts) = ask(&mut h, areas.clone(), vec![without_schema])
        .await
        .unwrap();
    assert!(
        about.line.contains(r#""table":"accounts""#),
        "{}",
        about.line
    );
    assert_eq!(about.topic, Topic::Areas(areas));
    assert!(answer.unwrap().contains("Nothing is changed"));
    assert_eq!(suggestion(&parts), Some(&vec![named("accounts", "People")]));
    assert!(kept(&h, LOCAL).await.is_empty());
}

#[tokio::test]
async fn a_suggestion_without_a_name_is_refused() {
    let mut h = Harness::new().await;
    let areas = vec![vec![table("accounts")]];
    let (_, answer, parts) = ask(&mut h, areas, vec![named("accounts", " ")])
        .await
        .unwrap();
    assert_eq!(answer.unwrap_err().code, ErrorCode::InvalidRequest);
    assert_eq!(suggestion(&parts), None);
}

#[tokio::test]
async fn areas_on_screen_have_to_hold_tables_of_the_database() {
    let mut h = Harness::new().await;
    for areas in [vec![], vec![vec![]], vec![vec![table("nowhere")]]] {
        let error = ask(&mut h, areas, vec![]).await.unwrap_err();
        assert!(
            matches!(error.code, ErrorCode::NotFound | ErrorCode::InvalidRequest),
            "{error:?}"
        );
    }
}

/// The window can show an index that is a little older than the database.
#[tokio::test]
async fn a_table_that_is_gone_does_not_keep_the_others_from_being_named() {
    let mut h = Harness::new().await;
    let areas = vec![
        vec![table("gone"), table("accounts"), table("gone_too")],
        vec![table("nowhere")],
        vec![table("events")],
    ];
    let (about, _, _) = ask(&mut h, areas, vec![named("accounts", "People")])
        .await
        .unwrap();
    assert_eq!(
        about.topic,
        Topic::Areas(vec![vec![table("accounts")], vec![table("events")]])
    );
    assert!(!about.line.contains("nowhere"), "{}", about.line);
}

#[tokio::test]
async fn outside_a_conversation_nothing_is_suggested() {
    let h = Harness::new().await;
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let call = ToolCall::SuggestAreaNames {
        connection_id: LOCAL.into(),
        names: vec![named("accounts", "People")],
    };
    let error = host.call(call).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::CapabilityDisabled);
}
