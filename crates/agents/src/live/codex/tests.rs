//! A shell script stands in for `codex app-server`. It answers with lines like the ones recorded
//! from version 0.180.0, and writes down how it was started and what it was told.

use super::super::{
    test_programs::{ends, is_running},
    testing::{Notes, prompt},
};
use super::*;
use crate::AgentProvider;
use mirno_contracts::{ProviderModel, ToolCall, ToolOutput};
use mirno_link::Gateway;
use std::{fs, os::unix::fs::PermissionsExt, time::Instant};
use tempfile::TempDir;

const ACCOUNT: &str = r#"{"account":{"type":"chatgpt","email":"person@example.com","planType":"plus"},"requiresOpenaiAuth":true}"#;
const STARTED: &str = r#"{"isolatedDynamicTools":true,"instructionSources":[],"thread":{"id":"t1","ephemeral":true}}"#;
const VERSION: &str = "codex-cli 0.180.0";
const DONE: &str =
    r#"{"method":"turn/completed","params":{"turn":{"status":"completed","error":null}}}"#;
const CALL: &str = r#"{"id":0,"method":"item/tool/call","params":{"tool":"list_targets","namespace":null,"arguments":{},"callId":"c1","threadId":"t1","turnId":"u1"}}"#;

fn prints(line: &str) -> String {
    format!("echo '{line}'")
}

fn says(text: &str) -> String {
    [
        json!({ "method": "item/started", "params": { "item": { "type": "agentMessage" } } }),
        json!({ "method": "item/agentMessage/delta", "params": { "delta": text } }),
    ]
    .map(|line| prints(&line.to_string()))
    .join("\n")
}

struct Script<'a> {
    version: &'a str,
    account: &'a str,
    started: &'a str,
    /// What the script does right after the session has begun.
    begun: &'a str,
    /// What the script does once it has the question.
    session: &'a str,
}

impl Default for Script<'_> {
    fn default() -> Self {
        Self {
            version: VERSION,
            account: ACCOUNT,
            started: STARTED,
            begun: "",
            session: "",
        }
    }
}

struct Fake {
    dir: TempDir,
    agent: Codex,
}

impl Script<'_> {
    async fn install(&self) -> Fake {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("Some Programs");
        fs::create_dir(&bin).unwrap();
        let program = bin.join("codex");
        let models = r#"{"data":[{"model":"small","displayName":"Small","description":"","isDefault":false,"supportedReasoningEfforts":[]},{"model":"large","displayName":"Large 2","description":"For hard work","isDefault":true,"supportedReasoningEfforts":[{"reasoningEffort":"low","description":"Quick"},{"reasoningEffort":"ultra","description":"Slow"}]}]}"#;
        let script = format!(
            "#!/bin/sh\nhere='{here}'\nif [ \"$1\" = --version ]; then echo '{version}'; exit; fi\n\
             printf '%s\\n' \"$*\" > \"$here/arguments\"\nenv > \"$here/environment\"\npwd > \"$here/folder\"\necho $$ > \"$here/pid\"\n\
             echo 'diagnostics' >&2\n\
             while IFS= read -r line; do\nprintf '%s\\n' \"$line\" >> \"$here/told\"\ncase \"$line\" in\n\
             *'\"method\":\"initialize\"'*) echo '{{\"id\":1,\"result\":{{}}}}';;\n\
             *'\"method\":\"account/read\"'*) echo '{{\"id\":2,\"result\":{account}}}';;\n\
             *'\"method\":\"model/list\"'*) echo '{{\"id\":3,\"result\":{models}}}';;\n\
             *'\"method\":\"thread/start\"'*) echo '{{\"id\":2,\"result\":{started}}}'\n{begun}\n;;\n\
             *'\"method\":\"turn/start\"'*) echo '{{\"id\":3,\"result\":{{}}}}'\n{session}\n;;\nesac\ndone\n",
            here = dir.path().display(),
            version = self.version,
            account = self.account,
            started = self.started,
            begun = self.begun,
            session = self.session,
        );
        fs::write(&program, script).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let data = dir.path().join("data");
        fs::create_dir(&data).unwrap();
        let surroundings = Surroundings::prepare(&data, Arc::new(Gateway::open(&data).await));
        let agent = Codex::new(Arc::new(surroundings)).in_folders(vec![
            bin,
            "/bin".into(),
            "/usr/bin".into(),
        ]);
        Fake { dir, agent }
    }
}

async fn fake(session: &str) -> Fake {
    let script = Script {
        session,
        ..Script::default()
    };
    script.install().await
}

impl Fake {
    fn wrote(&self, name: &str) -> String {
        fs::read_to_string(self.dir.path().join(name)).unwrap_or_default()
    }

    /// The parameters of a request that was made once.
    fn told(&self, method: &str) -> Value {
        let told = self.wrote("told");
        let mut found = told
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|line| line["method"] == method);
        let params = found.next().expect(method)["params"].take();
        assert!(found.next().is_none(), "{method} was sent twice");
        params
    }
}

struct Ran {
    outcome: Result<TurnOutcome, ServiceError>,
    text: String,
    notes: Vec<String>,
}

async fn run(fake: &Fake, prompt: Prompt) -> Ran {
    let notes = Arc::new(Notes::default());
    let (events, mut heard) = mpsc::channel(64);
    let (_keep, stop) = watch::channel(false);
    let outcome = fake.agent.prompt(prompt, notes.clone(), events, stop).await;
    let mut text = String::new();
    while let Some(ProviderEvent::Text(part)) = heard.recv().await {
        text.push_str(&part);
    }
    Ran {
        outcome,
        text,
        notes: notes.all(),
    }
}

#[tokio::test]
async fn status_says_what_is_missing_and_which_models_there_are() {
    let ready = fake("").await;
    let found = ready.agent.discover().await;
    assert_eq!(
        found.status,
        ProviderStatus::Ready {
            version: "0.180.0".to_owned()
        }
    );
    let model = |id: &str, name: &str, description: Option<&str>, efforts: &[&str]| ProviderModel {
        id: id.to_owned(),
        name: name.to_owned(),
        description: description.map(str::to_owned),
        efforts: efforts.iter().map(|&effort| effort.to_owned()).collect(),
    };
    let expected = [
        model("large", "Large 2", Some("For hard work"), &["low", "ultra"]),
        model("small", "Small", None, &[]),
    ];
    assert_eq!(found.models, expected, "its own choice is first");
    let pid = ready.wrote("pid");
    assert!(!is_running(&pid), "looking leaves nothing running");

    let status = async |script: Script<'_>| script.install().await.agent.discover().await.status;
    let old = Script {
        version: "codex-cli 0.179.9",
        ..Script::default()
    };
    assert!(matches!(
        status(old).await,
        ProviderStatus::UnsupportedVersion { .. }
    ));
    let out = Script {
        account: r#"{"account":null,"requiresOpenaiAuth":true}"#,
        ..Script::default()
    };
    assert!(matches!(
        status(out).await,
        ProviderStatus::NotAuthenticated { .. }
    ));
    // A model on this computer or another service, which Codex reaches without an account.
    let elsewhere = Script {
        account: r#"{"account":null,"requiresOpenaiAuth":false}"#,
        ..Script::default()
    };
    assert!(matches!(
        status(elsewhere).await,
        ProviderStatus::Ready { .. }
    ));
    let odd = Script {
        account: r#""SENTINEL""#,
        ..Script::default()
    };
    let ProviderStatus::Unavailable { reason } = status(odd).await else {
        panic!("not unavailable");
    };
    assert!(!reason.contains("SENTINEL"));
    let nowhere = fake("").await.agent.in_folders(vec![]);
    assert_eq!(
        nowhere.discover().await.status,
        ProviderStatus::NotInstalled
    );
}

#[tokio::test]
async fn an_answer_arrives_as_paragraphs_with_its_calls_in_between() {
    let session = [
        "echo not json".to_owned(),
        says("First"),
        prints(CALL),
        "IFS= read -r answer; printf '%s\\n' \"$answer\" > \"$here/answer\"".to_owned(),
        says("Second"),
        prints(DONE),
    ]
    .join("\n");
    let fake = fake(&session).await;
    let ran = run(&fake, prompt()).await;
    assert_eq!(ran.outcome, Ok(TurnOutcome::Completed));
    assert_eq!(ran.text, "First\n\nSecond");
    assert_eq!(ran.notes, ["tool list_targets"]);
    let answer: Value = serde_json::from_str(&fake.wrote("answer")).unwrap();
    assert_eq!(
        answer,
        json!({ "id": 0, "result": { "success": true, "contentItems": [{ "type": "inputText", "text": "ok" }] } })
    );
}

#[tokio::test]
async fn a_tool_that_does_not_exist_is_refused_without_ending_the_answer() {
    let session = [
        prints(&CALL.replace("list_targets", "approve_change")),
        "IFS= read -r answer; printf '%s\\n' \"$answer\" > \"$here/answer\"".to_owned(),
        prints(DONE),
    ]
    .join("\n");
    let fake = fake(&session).await;
    let ran = run(&fake, prompt()).await;
    assert_eq!(ran.outcome, Ok(TurnOutcome::Completed));
    assert!(ran.notes.is_empty());
    let answer: Value = serde_json::from_str(&fake.wrote("answer")).unwrap();
    assert_eq!(answer["result"]["success"], false);
}

#[tokio::test]
async fn the_session_has_our_tools_and_nothing_of_the_person() {
    let fake = fake(&prints(DONE)).await;
    run(&fake, prompt()).await.outcome.unwrap();

    assert_eq!(fake.wrote("arguments").trim(), "app-server");
    let session = fake.told("thread/start");
    assert_eq!(session["isolatedDynamicTools"], true);
    assert_eq!(session["ephemeral"], true);
    assert_eq!(session["environments"], json!([]));
    assert_eq!(session["approvalPolicy"], "never");
    assert_eq!(session["sandbox"], "read-only");
    assert_eq!(session["developerInstructions"], "");
    assert_eq!(session["model"], Value::Null, "only a listed model is used");
    let names: Vec<&str> = session["dynamicTools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    let ours: Vec<&str> = tool_definitions().iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ours);
    let instructions = session["baseInstructions"].as_str().unwrap();
    assert!(
        !instructions.contains("{{"),
        "every placeholder is filled in"
    );
    assert!(instructions.contains("(connection id `con_lumen`)"));

    let shell_adds = [
        "PWD",
        "OLDPWD",
        "SHLVL",
        "_",
        "PATH",
        "__CF_USER_TEXT_ENCODING",
    ];
    let environment = fake.wrote("environment");
    for (name, _) in environment.lines().filter_map(|line| line.split_once('=')) {
        let own = &defaults().agents.codex.environment;
        let listed = defaults()
            .agents
            .environment
            .iter()
            .chain(own)
            .any(|n| n == name);
        assert!(listed || shell_adds.contains(&name), "{name} was passed on");
    }
    assert!(fake.wrote("folder").trim().ends_with("data/agents"));
}

#[tokio::test]
async fn a_listed_model_and_the_question_are_passed_on() {
    let fake = fake(&prints(DONE)).await;
    fake.agent.discover().await;
    fs::remove_file(fake.dir.path().join("told")).unwrap();
    let mut asked = prompt();
    asked.model = Some("large".to_owned());
    asked.effort = Some("ultra".to_owned());
    let message = briefing::message(&asked);
    run(&fake, asked).await.outcome.unwrap();
    assert_eq!(fake.told("thread/start")["model"], "large");
    let question = fake.told("turn/start");
    assert_eq!(question["effort"], "ultra");
    assert_eq!(question["threadId"], "t1");
    assert_eq!(
        question["input"],
        json!([{ "type": "text", "text": message }])
    );
}

/// The answer must not come from another model without a word, and nothing is sent first.
#[tokio::test]
async fn a_model_that_is_not_listed_fails_before_anything_is_sent() {
    let fake = fake(&prints(DONE)).await;
    fake.agent.discover().await;
    fs::remove_file(fake.dir.path().join("told")).unwrap();
    let mut asked = prompt();
    asked.model = Some("gone".to_owned());
    let error = run(&fake, asked).await.outcome.unwrap_err();
    assert_eq!(error.code, ErrorCode::ProviderUnavailable);
    assert!(
        error.message.contains("Choose another model"),
        "{}",
        error.message
    );
    assert_eq!(fake.wrote("told"), "", "nothing was sent");
}

/// The question is never sent, and no call passes.
#[tokio::test]
async fn a_session_that_is_not_isolated_gets_no_question() {
    let started = |change: fn(&mut Value)| {
        let mut started: Value = serde_json::from_str(STARTED).unwrap();
        change(&mut started);
        started.to_string()
    };
    for started in [
        started(|s| s["isolatedDynamicTools"] = json!(false)),
        started(|s| {
            s.as_object_mut().unwrap().remove("isolatedDynamicTools");
        }),
        started(|s| s["instructionSources"] = json!(["/home/person/AGENTS.md"])),
        started(|s| {
            s.as_object_mut().unwrap().remove("instructionSources");
        }),
        started(|s| s["thread"]["ephemeral"] = json!(false)),
        r#"{"odd":true}"#.to_owned(),
    ] {
        let script = Script {
            started: &started,
            begun: &prints(CALL),
            session: &prints(DONE),
            ..Script::default()
        };
        let fake = script.install().await;
        let ran = run(&fake, prompt()).await;
        assert_eq!(
            ran.outcome.unwrap_err().code,
            ErrorCode::ProviderUnavailable,
            "{started}"
        );
        assert!(!fake.wrote("told").contains("turn/start"), "{started}");
        assert!(ran.notes.is_empty(), "{started}");
        assert!(!is_running(&fake.wrote("pid")));
    }
}

#[tokio::test]
async fn using_anything_else_ends_the_answer_at_once() {
    for breach in [
        r#"{"method":"item/started","params":{"item":{"type":"commandExecution"}}}"#,
        r#"{"id":4,"method":"item/commandExecution/requestApproval","params":{}}"#,
    ] {
        let session = format!(
            "{}\n{}\n{}\nsleep 30",
            says("Hm"),
            prints(breach),
            prints(CALL)
        );
        let fake = fake(&session).await;
        let began = Instant::now();
        let ran = run(&fake, prompt()).await;
        assert_eq!(
            ran.outcome.unwrap_err().code,
            ErrorCode::ProviderUnavailable
        );
        assert!(ran.notes.is_empty());
        assert!(began.elapsed() < Duration::from_secs(10));
        assert!(!is_running(&fake.wrote("pid")));
    }
}

#[tokio::test]
async fn a_program_that_ends_early_is_an_error() {
    let fake = fake(&format!("{}\nexit 3", says("Half"))).await;
    let ran = run(&fake, prompt()).await;
    assert_eq!(ran.text, "Half");
    assert_eq!(
        ran.outcome.unwrap_err().code,
        ErrorCode::ProviderUnavailable
    );
}

/// Says when a call has begun, and when it was given up. It never finishes by itself.
struct Waiting(Arc<Notes>, mpsc::Sender<()>);

struct GivenUp(Arc<Notes>);

impl Drop for GivenUp {
    fn drop(&mut self) {
        self.0.add("given up");
    }
}

#[async_trait]
impl ToolHost for Waiting {
    async fn call(&self, _call: ToolCall) -> Result<ToolOutput, ServiceError> {
        let _given_up = GivenUp(self.0.clone());
        self.1.send(()).await.unwrap();
        std::future::pending().await
    }
}

/// The program ignores a polite request, and its own child would outlive it.
#[tokio::test]
async fn stopping_ends_the_calls_the_program_and_all_it_started() {
    let session = format!(
        "trap '' TERM\n(trap '' TERM; while :; do sleep 1; done) &\necho $! > \"$here/child\"\n{}\nwhile :; do sleep 1; done",
        prints(CALL)
    );
    let fake = Arc::new(fake(&session).await);
    let (events, _heard) = mpsc::channel(64);
    let (stop, stopping) = watch::channel(false);
    let notes = Arc::new(Notes::default());
    let (began, mut begun) = mpsc::channel(1);
    let tools = Arc::new(Waiting(notes.clone(), began));
    let asked = tokio::spawn({
        let fake = Arc::clone(&fake);
        async move { fake.agent.prompt(prompt(), tools, events, stopping).await }
    });
    begun.recv().await.unwrap();
    let (program, child) = (fake.wrote("pid"), fake.wrote("child"));
    assert!(is_running(&program) && is_running(&child));
    assert!(notes.all().is_empty());
    stop.send(true).unwrap();
    assert_eq!(asked.await.unwrap(), Ok(TurnOutcome::Stopped));
    assert_eq!(notes.all(), ["given up"]);
    assert!(ends(&program).await, "the program");
    assert!(ends(&child).await, "what it started");
}

/// Every call is answered under its own id, also when many come at once.
#[tokio::test]
async fn calls_that_come_together_are_all_answered() {
    let count = defaults().link.calls_per_connection_max * 2;
    let calls: Vec<String> = (0..count)
        .map(|id| prints(&CALL.replace("\"id\":0", &format!("\"id\":\"call-{id}\""))))
        .collect();
    let session = format!(
        "{}\nfor n in $(seq {count}); do IFS= read -r answer; printf '%s\\n' \"$answer\" >> \"$here/answer\"; done\n{}",
        calls.join("\n"),
        prints(DONE)
    );
    let fake = fake(&session).await;
    let ran = run(&fake, prompt()).await;
    assert_eq!(ran.outcome, Ok(TurnOutcome::Completed));
    assert_eq!(ran.notes.len(), count);
    let answers = fake.wrote("answer");
    for id in 0..count {
        let id = format!("\"id\":\"call-{id}\"");
        assert_eq!(answers.matches(&id).count(), 1, "{id}");
    }
}

#[tokio::test]
async fn arguments_that_are_not_an_object_are_refused() {
    let odd = CALL.replace("\"arguments\":{}", "\"arguments\":\"all of them\"");
    let session = format!(
        "{}\nIFS= read -r answer; printf '%s\\n' \"$answer\" > \"$here/answer\"\n{}",
        prints(&odd),
        prints(DONE)
    );
    let fake = fake(&session).await;
    let ran = run(&fake, prompt()).await;
    assert_eq!(ran.outcome, Ok(TurnOutcome::Completed));
    assert!(ran.notes.is_empty());
    let answer: Value = serde_json::from_str(&fake.wrote("answer")).unwrap();
    assert_eq!(answer["result"]["success"], false);
}

/// Time jumps ahead whenever nothing else is left to do.
#[tokio::test(start_paused = true)]
async fn a_session_that_does_not_begin_is_given_up() {
    let fake = fake("").await;
    let program = fake.dir.path().join("Some Programs/codex");
    fs::write(&program, "#!/bin/sh\nsleep 60\n").unwrap();
    let error = run(&fake, prompt()).await.outcome.unwrap_err();
    assert!(error.message.contains("in time"), "{}", error.message);
}

#[tokio::test]
async fn only_so_many_calls_run_and_wait_at_once() {
    let limits = &defaults().link;
    let notes = Arc::new(Notes::default());
    let (began, mut begun) = mpsc::channel(limits.calls_waiting_max);
    let mut calls = Calls::new(Arc::new(Waiting(notes.clone(), began)));
    let mut refusals = Vec::new();
    for id in 0..=limits.calls_waiting_max {
        let call = wire::Call {
            id: json!(id),
            tool: "list_targets".to_owned(),
            arguments: json!({}),
        };
        refusals.extend(calls.start(call));
    }
    // The one that is too many is answered at once, to be written before anything more is read.
    assert_eq!(refusals.len(), 1);
    let refused: Value = serde_json::from_str(&refusals[0]).unwrap();
    assert_eq!(refused["id"], limits.calls_waiting_max);
    assert_eq!(refused["result"]["success"], false);
    for _ in 0..limits.calls_per_connection_max {
        begun.recv().await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(begun.try_recv().is_err(), "the others wait");
    calls.end().await;
    assert_eq!(notes.all().len(), limits.calls_per_connection_max);
}

struct Breaking;

#[async_trait]
impl ToolHost for Breaking {
    async fn call(&self, _call: ToolCall) -> Result<ToolOutput, ServiceError> {
        panic!("SENTINEL-ROW-VALUE")
    }
}

#[derive(Clone, Default)]
struct Written(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Written {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_tool_call_that_panics_leaves_its_text_out_of_the_log() {
    let written = Written::default();
    let log = written.clone();
    let _kept = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_writer(move || log.clone())
            .finish(),
    );
    let mut calls = Calls::new(Arc::new(Breaking));
    let call = wire::Call {
        id: json!(1),
        tool: "list_targets".into(),
        arguments: json!({}),
    };
    assert_eq!(calls.start(call), None);
    assert_eq!(calls.answered().await, None);
    let text = String::from_utf8(written.0.lock().unwrap().clone()).unwrap();
    assert!(text.contains("a tool call broke down"), "{text}");
    assert!(!text.contains("SENTINEL"), "{text}");
}
