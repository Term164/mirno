//! Help for the person: is there a newer version, what can be told about a problem, and where to
//! read on. Nothing here sends anything about a person or a database.

use crate::Service;
use async_trait::async_trait;
use mirno_contracts::{
    ConnectionStatus, ErrorCode, HelpPlace, MenuAction, Provider, ProviderStatus, ServiceError,
    ServiceEvent, UpdateCheck,
    defaults::{Help, Repository},
};
use semver::Version;
use std::{collections::BTreeSet, fmt::Write, sync::Arc};

/// Native things only the host can do. The webview reaches them only through requests that name
/// one of a few places.
#[async_trait]
pub trait HelpHost: Send + Sync {
    /// The system Mirno runs on, with its version.
    async fn system(&self) -> String {
        format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH)
    }
    /// The last lines of the log, oldest first. `None` when this host keeps none.
    async fn last_log_lines(&self, _most: usize) -> Option<Vec<String>> {
        None
    }
    async fn open(&self, _place: HelpPlace) -> Result<(), ServiceError> {
        Err(disabled("This works in the app, not in a browser."))
    }
    /// The version of the newest public release. `None` while there is none.
    async fn newest_release(&self) -> Result<Option<Version>, ServiceError> {
        Err(disabled("This works in the app, not in a browser."))
    }
}

/// For hosts without a system to open things in, such as the development bridge.
pub struct NoHelpHost;

impl HelpHost for NoHelpHost {}

pub(crate) struct HelpDesk {
    pub(crate) host: Arc<dyn HelpHost>,
    pub(crate) help: Help,
    pub(crate) repository: Repository,
}

impl HelpDesk {
    fn need_public_pages(&self) -> Result<(), ServiceError> {
        if self.repository.public {
            return Ok(());
        }
        Err(disabled(
            "Mirno has no public releases yet. This works from the first one on.",
        ))
    }
}

fn disabled(message: &str) -> ServiceError {
    ServiceError::new(ErrorCode::CapabilityDisabled, message)
}

impl Service {
    pub(crate) async fn check_for_update(&self) -> Result<UpdateCheck, ServiceError> {
        self.help.need_public_pages()?;
        let newest = self.help.host.newest_release().await?;
        // A build whose own version cannot be read is offered every release.
        let own = Version::parse(&self.app_version).ok();
        Ok(match newest {
            Some(newest) if own.is_none_or(|own| newest > own) => UpdateCheck::Available {
                version: newest.to_string(),
            },
            _ => UpdateCheck::Newest,
        })
    }

    pub(crate) async fn open_help(&self, place: HelpPlace) -> Result<(), ServiceError> {
        if place != HelpPlace::LogFile {
            self.help.need_public_pages()?;
        }
        self.help.host.open(place).await
    }

    /// Names no connection, table, person or folder. The log keeps values out by itself.
    pub(crate) async fn problem_report(&self) -> String {
        let mut report = format!("Mirno {}\n", self.app_version);
        let mut line = |text: String| {
            let _ = writeln!(report, "{text}");
        };
        line(format!("System: {}", self.help.host.system().await));
        let databases: BTreeSet<String> = self
            .connections
            .all()
            .iter()
            .map(|rt| {
                let connection = rt.view();
                match connection.status {
                    ConnectionStatus::Connected { server_version } => server_version,
                    _ => format!("{:?}", connection.dialect),
                }
            })
            .collect();
        if !databases.is_empty() {
            let databases: Vec<_> = databases.into_iter().collect();
            line(format!("Databases: {}", databases.join(", ")));
        }
        for provider in self.providers.list() {
            line(format!("{}: {}", provider.name, state_of(&provider)));
        }
        match self
            .help
            .host
            .last_log_lines(self.help.help.report_log_lines)
            .await
        {
            Some(lines) => {
                line("\nLog:".to_owned());
                for text in lines {
                    line(text);
                }
            }
            None => line("\nThis build keeps no log.".to_owned()),
        }
        report
    }

    /// Passes on what a person picked in the menu bar of the system.
    pub async fn menu(&self, action: MenuAction) {
        self.hub.broadcast(ServiceEvent::Menu { action }).await;
    }
}

/// Without the reasons, which can name a folder of the person.
fn state_of(provider: &Provider) -> String {
    match &provider.status {
        ProviderStatus::Checking => "being checked".to_owned(),
        ProviderStatus::Ready { version } => format!("ready, {version}"),
        ProviderStatus::NotInstalled => "not installed".to_owned(),
        ProviderStatus::NotAuthenticated { version } => format!("not signed in, {version}"),
        ProviderStatus::UnsupportedVersion { version, .. } => {
            format!("version not supported, {version}")
        }
        ProviderStatus::Unavailable { .. } => "not available".to_owned(),
    }
}
