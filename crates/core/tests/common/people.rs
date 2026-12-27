//! Stand-ins for the clock, the person who confirms, the host and the agent.

use super::PROVIDER;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use mirno_agents::{AgentProvider, ProgramChoice, Prompt, ProviderEvent, ToolHost};
use mirno_contracts::{
    AgentProgram, FilePurpose, HelpPlace, ProposalId, Provider, ProviderCapabilities,
    ProviderStatus, ServiceError, TurnOutcome,
};
use mirno_core::{
    AccessPrompt, AccountsPrompt, ChangePrompt, Clock, FileDialogs, ForgetPrompt, HelpHost,
    HostKeyProbe, HostWindows, LoweringPrompt, ObservedHostKey, PairingPrompt, Question,
    ReadingPrompt, RemovalPrompt, SettlePrompt, SetupTarget, TrustedConfirmation,
};
use mirno_drivers::DriverError;
use std::{
    collections::VecDeque,
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::Notify,
    sync::{mpsc, watch},
};

pub struct TestClock(pub Mutex<DateTime<Utc>>);

impl TestClock {
    pub fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new("2026-12-22T09:00:00Z".parse().unwrap())))
    }
    pub fn advance(&self, seconds: i64) {
        let mut now = self.0.lock().unwrap();
        *now += chrono::Duration::seconds(seconds);
    }
}

impl Clock for TestClock {
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }
}

pub struct TestConfirmation {
    pub answer: AtomicBool,
    pub gated: AtomicBool,
    pub release: Notify,
    pub entered: Notify,
    pub prompts: Mutex<Vec<AccessPrompt>>,
    /// Answer to removals, to lowering an environment and to pairing.
    pub allow_changes: AtomicBool,
    pub removals: Mutex<Vec<RemovalPrompt>>,
    pub lowerings: Mutex<Vec<LoweringPrompt>>,
    pub readings: Mutex<Vec<ReadingPrompt>>,
    pub accounts: Mutex<Vec<AccountsPrompt>>,
    pub pairings: Mutex<Vec<PairingPrompt>>,
    pub changes: Mutex<Vec<ChangePrompt>>,
    pub settlements: Mutex<Vec<SettlePrompt>>,
    pub forgettings: Mutex<Vec<ForgetPrompt>>,
    /// Whether the dialog of a change shows it to a person.
    pub shows_changes: AtomicBool,
    /// Happens while the dialog of a change is open.
    pub meanwhile: Mutex<Option<Meanwhile>>,
}

pub type Meanwhile = Box<dyn FnOnce() -> Pin<Box<dyn Future<Output = ()> + Send>> + Send>;

impl TestConfirmation {
    pub fn new(answer: bool) -> Arc<Self> {
        Arc::new(Self {
            answer: AtomicBool::new(answer),
            gated: AtomicBool::new(false),
            release: Notify::new(),
            entered: Notify::new(),
            prompts: Mutex::new(Vec::new()),
            allow_changes: AtomicBool::new(true),
            removals: Mutex::new(Vec::new()),
            lowerings: Mutex::new(Vec::new()),
            readings: Mutex::new(Vec::new()),
            accounts: Mutex::new(Vec::new()),
            pairings: Mutex::new(Vec::new()),
            changes: Mutex::new(Vec::new()),
            settlements: Mutex::new(Vec::new()),
            forgettings: Mutex::new(Vec::new()),
            shows_changes: AtomicBool::new(true),
            meanwhile: Mutex::new(None),
        })
    }
    pub fn prompt_count(&self) -> usize {
        self.prompts.lock().unwrap().len()
    }
}

#[async_trait]
impl TrustedConfirmation for TestConfirmation {
    async fn confirm(&self, question: Question) -> bool {
        match question {
            Question::Access(prompt) => {
                self.prompts.lock().unwrap().push(prompt);
                if self.gated.load(Ordering::SeqCst) {
                    self.entered.notify_one();
                    self.release.notified().await;
                }
                return self.answer.load(Ordering::SeqCst);
            }
            Question::Removal(prompt) => self.removals.lock().unwrap().push(prompt),
            Question::Lowering(prompt) => self.lowerings.lock().unwrap().push(prompt),
            Question::Reading(prompt) => self.readings.lock().unwrap().push(prompt),
            Question::Accounts(prompt) => self.accounts.lock().unwrap().push(prompt),
            Question::Pairing(prompt) => self.pairings.lock().unwrap().push(prompt),
            Question::Change(prompt) => {
                self.changes.lock().unwrap().push(prompt);
                let meanwhile = self.meanwhile.lock().unwrap().take();
                if let Some(meanwhile) = meanwhile {
                    meanwhile().await;
                }
            }
            Question::Settlement(prompt) => self.settlements.lock().unwrap().push(prompt),
            Question::Forgetting(prompt) => self.forgettings.lock().unwrap().push(prompt),
        }
        self.allow_changes.load(Ordering::SeqCst)
    }

    fn shows_changes(&self) -> bool {
        self.shows_changes.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
pub struct TestSetupHost {
    pub opened: Mutex<Vec<SetupTarget>>,
    pub reviews: Mutex<Vec<ProposalId>>,
    pub chosen: Mutex<VecDeque<Option<PathBuf>>>,
    /// The agents a program was asked for, with the program in use then.
    pub programs: Mutex<Vec<(String, Option<PathBuf>)>>,
    /// The names suggested for files.
    pub suggested: Mutex<Vec<String>>,
    /// Nobody answers the dialog for a program.
    pub keeps_open: AtomicBool,
}

#[async_trait]
impl HostWindows for TestSetupHost {
    async fn open_setup(&self, target: SetupTarget) -> Result<(), ServiceError> {
        self.opened.lock().unwrap().push(target);
        Ok(())
    }
    async fn open_review(&self, proposal: ProposalId) -> Result<(), ServiceError> {
        self.reviews.lock().unwrap().push(proposal);
        Ok(())
    }
}

#[async_trait]
impl FileDialogs for TestSetupHost {
    async fn choose_file(&self, _purpose: FilePurpose) -> Result<Option<PathBuf>, ServiceError> {
        Ok(self.chosen.lock().unwrap().pop_front().flatten())
    }
    async fn choose_program(
        &self,
        name: &str,
        near: Option<PathBuf>,
    ) -> Result<Option<PathBuf>, ServiceError> {
        self.programs.lock().unwrap().push((name.to_owned(), near));
        if self.keeps_open.load(Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
        Ok(self.chosen.lock().unwrap().pop_front().flatten())
    }
    async fn choose_save_path(&self, name: &str) -> Result<Option<PathBuf>, ServiceError> {
        self.suggested.lock().unwrap().push(name.to_owned());
        Ok(self.chosen.lock().unwrap().pop_front().flatten())
    }
}

pub struct TestProbe {
    pub answer: Mutex<Result<ObservedHostKey, DriverError>>,
    pub calls: AtomicUsize,
    /// The key each call asked for.
    pub pins: Mutex<Vec<Option<String>>>,
}

impl TestProbe {
    pub const FINGERPRINT: &'static str = "SHA256:AbCdEfGhIjKlMnOpQrStUvWxYz0123456789+/AbCdE";
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            answer: Mutex::new(Ok(ObservedHostKey {
                algorithm: "ssh-ed25519".into(),
                fingerprint: Self::FINGERPRINT.into(),
            })),
            calls: AtomicUsize::new(0),
            pins: Mutex::default(),
        })
    }
}

#[async_trait]
impl HostKeyProbe for TestProbe {
    async fn probe(
        &self,
        _host: &str,
        _port: u16,
        pinned: Option<&str>,
    ) -> Result<ObservedHostKey, DriverError> {
        self.pins.lock().unwrap().push(pinned.map(str::to_owned));
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.answer.lock().unwrap().clone()
    }
}

pub type Script = Arc<
    dyn Fn(
            Prompt,
            Arc<dyn ToolHost>,
            mpsc::Sender<ProviderEvent>,
            watch::Receiver<bool>,
        ) -> Pin<Box<dyn Future<Output = Result<TurnOutcome, ServiceError>> + Send>>
        + Send
        + Sync,
>;

pub struct ScriptProvider {
    pub id: &'static str,
    pub name: &'static str,
    pub script: Arc<Mutex<Script>>,
    pub leaves_device: bool,
    /// `None` for a provider without a program to pick.
    pub choice: Option<ProgramChoice>,
}

impl ScriptProvider {
    fn described(&self) -> Provider {
        Provider {
            id: self.id.into(),
            name: self.name.into(),
            status: ProviderStatus::Ready {
                version: "1".into(),
            },
            capabilities: ProviderCapabilities {
                resume: false,
                partial_text: true,
                interrupt: true,
                isolated: true,
            },
            setup: None,
            program: self.choice.as_ref().map(|choice| AgentProgram {
                path: choice.get().map(|path| path.display().to_string()),
                chosen: choice.get().is_some(),
            }),
            leaves_device: self.leaves_device,
            models: vec![],
            disclosure: None,
            examples: vec![],
        }
    }
}

#[async_trait]
impl AgentProvider for ScriptProvider {
    /// One with a program is known before Mirno looked, like the real ones.
    fn at_start(&self) -> Option<Provider> {
        self.choice.as_ref().map(|_| self.described())
    }
    fn program_choice(&self) -> Option<&ProgramChoice> {
        self.choice.as_ref()
    }
    async fn discover(&self) -> Provider {
        self.described()
    }
    async fn prompt(
        &self,
        prompt: Prompt,
        tools: Arc<dyn ToolHost>,
        events: mpsc::Sender<ProviderEvent>,
        stop: watch::Receiver<bool>,
    ) -> Result<TurnOutcome, ServiceError> {
        let script = self.script.lock().unwrap().clone();
        script(prompt, tools, events, stop).await
    }
}

/// Opens nothing and keeps what it was asked to open.
#[derive(Default)]
pub struct TestHelpHost {
    pub newest: Mutex<Option<&'static str>>,
    pub opened: Mutex<Vec<HelpPlace>>,
}

#[async_trait]
impl HelpHost for TestHelpHost {
    async fn system(&self) -> String {
        "Test system 1".into()
    }

    async fn last_log_lines(&self, most: usize) -> Option<Vec<String>> {
        Some((0..most).map(|n| format!("line {n}")).collect())
    }

    async fn open(&self, place: HelpPlace) -> Result<(), ServiceError> {
        self.opened.lock().unwrap().push(place);
        Ok(())
    }

    async fn newest_release(&self) -> Result<Option<semver::Version>, ServiceError> {
        Ok(self.newest.lock().unwrap().map(|v| v.parse().unwrap()))
    }
}
