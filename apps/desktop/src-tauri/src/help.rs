//! Opens the few places help is in, with the program the system has for them. No address or path
//! comes from a window.

use async_trait::async_trait;
use mirno_contracts::{ErrorCode, HelpPlace, ServiceError, defaults};
use mirno_core::HelpHost;
use semver::Version;
use std::{ffi::OsString, process::Command};
use tauri::async_runtime::spawn_blocking;

use crate::{logging, updates};

pub struct NativeHelpHost;

#[async_trait]
impl HelpHost for NativeHelpHost {
    async fn system(&self) -> String {
        let name = spawn_blocking(system_name).await.ok().flatten();
        format!(
            "{} ({})",
            name.unwrap_or_else(|| std::env::consts::OS.to_owned()),
            std::env::consts::ARCH
        )
    }

    async fn last_log_lines(&self, most: usize) -> Option<Vec<String>> {
        let file = logging::file()?;
        spawn_blocking(move || file.last_lines(most, std::env::home_dir().as_deref()))
            .await
            .ok()
    }

    async fn open(&self, place: HelpPlace) -> Result<(), ServiceError> {
        open(place).await
    }

    async fn newest_release(&self) -> Result<Option<Version>, ServiceError> {
        updates::newest(defaults()).await
    }
}

pub async fn open(place: HelpPlace) -> Result<(), ServiceError> {
    let (program, arguments) = match address(place) {
        Some(address) => browser(address),
        None => {
            let file = logging::file()
                .ok_or_else(|| failed("Mirno could not write a log file in this session."))?;
            folder_of(file.path())
        }
    };
    let opened = spawn_blocking(move || {
        Command::new(program)
            .args(arguments)
            .status()
            .map(|status| status.success())
    });
    match opened.await {
        Ok(Ok(true)) => Ok(()),
        // The file manager of Windows says it failed when it did not.
        Ok(Ok(false)) if cfg!(windows) => Ok(()),
        _ => Err(failed("The system could not open it.")),
    }
}

fn failed(message: &str) -> ServiceError {
    ServiceError::new(ErrorCode::CapabilityDisabled, message)
}

/// `None` for what is not on the web.
fn address(place: HelpPlace) -> Option<String> {
    let help = &defaults().help;
    let path = match place {
        HelpPlace::Guide => &help.guide_path,
        HelpPlace::Releases => &help.releases_path,
        HelpPlace::Problem => &help.problem_path,
        HelpPlace::LogFile => return None,
    };
    Some(format!("{}{path}", defaults().product.repository.url))
}

type Start = (&'static str, Vec<OsString>);

#[cfg(target_os = "macos")]
fn browser(address: String) -> Start {
    ("/usr/bin/open", vec![address.into()])
}

#[cfg(target_os = "macos")]
fn folder_of(file: &std::path::Path) -> Start {
    ("/usr/bin/open", vec!["-R".into(), file.into()])
}

#[cfg(windows)]
fn browser(address: String) -> Start {
    (
        "rundll32.exe",
        vec!["url.dll,FileProtocolHandler".into(), address.into()],
    )
}

#[cfg(windows)]
fn folder_of(file: &std::path::Path) -> Start {
    let mut selected = OsString::from("/select,");
    selected.push(file);
    ("explorer.exe", vec![selected])
}

#[cfg(not(any(target_os = "macos", windows)))]
fn browser(address: String) -> Start {
    ("xdg-open", vec![address.into()])
}

#[cfg(not(any(target_os = "macos", windows)))]
fn folder_of(file: &std::path::Path) -> Start {
    let folder = file.parent().unwrap_or(file);
    ("xdg-open", vec![folder.into()])
}

#[cfg(target_os = "macos")]
fn system_name() -> Option<String> {
    let said = Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .ok()?;
    let version = String::from_utf8(said.stdout).ok()?;
    Some(format!("macOS {}", version.trim()))
}

#[cfg(windows)]
fn system_name() -> Option<String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let said = Command::new("cmd.exe")
        .args(["/c", "ver"])
        .creation_flags(NO_WINDOW)
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&said.stdout).trim().to_owned())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn system_name() -> Option<String> {
    let text = std::fs::read_to_string("/etc/os-release").ok()?;
    let name = text
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))?;
    Some(name.trim_matches('"').to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_is_in_the_repository_and_the_log_is_not_on_the_web() {
        for place in [HelpPlace::Guide, HelpPlace::Releases, HelpPlace::Problem] {
            let address = address(place).unwrap();
            assert!(address.starts_with(&defaults().product.repository.url));
            assert!(address.starts_with("https://"));
        }
        assert_eq!(address(HelpPlace::LogFile), None);
    }

    #[test]
    fn the_system_has_a_name() {
        assert!(system_name().unwrap().chars().any(|c| c.is_ascii_digit()));
    }
}
