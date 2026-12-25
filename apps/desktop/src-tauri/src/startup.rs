//! Builds the service this app runs: its data folder, the credential store, the native dialogs
//! and, in a build that has them, the sample projects.

use crate::{confirm::NativeConfirmation, help::NativeHelpHost, setup::NativeHost};
use mirno_contracts::{ErrorCode, ServiceError};
use mirno_core::{Gateway, Service, ServiceConfig, SetupConfig};
use mirno_store::KeyringStore;
use std::sync::Arc;
use tauri::{AppHandle, Manager};

pub async fn build_service(handle: &AppHandle) -> Result<Arc<Service>, ServiceError> {
    let data_dir = handle.path().app_data_dir().map_err(|_| {
        ServiceError::new(
            ErrorCode::Internal,
            "The app data folder could not be found.",
        )
    })?;
    let host = Arc::new(NativeHost::new(handle.clone()));
    // Secrets go to the operating system credential store and nowhere else.
    let setup = SetupConfig::new(
        Arc::new(KeyringStore::new(
            mirno_contracts::defaults().product.slug.clone(),
        )),
        host.clone(),
        host,
    );
    let mut config = ServiceConfig::new(
        &data_dir,
        &handle.package_info().version.to_string(),
        Arc::new(NativeConfirmation::new(handle.clone())),
        setup,
    );
    config.help = Arc::new(NativeHelpHost);
    #[cfg(feature = "samples")]
    {
        config = with_samples(config).await?;
    }
    let gateway = Arc::new(Gateway::open(&data_dir).await);
    let agents = mirno_agents::live::providers(&data_dir, Arc::clone(&gateway));
    config.providers.extend(agents);
    config.gateway = gateway;
    Service::start(config).await
}

#[cfg(feature = "samples")]
async fn with_samples(mut config: ServiceConfig) -> Result<ServiceConfig, ServiceError> {
    const FAILED: &str = "Preparing the sample data failed.";
    let data_dir = config.data_dir.clone();
    let samples =
        tauri::async_runtime::spawn_blocking(move || mirno_samples::Samples::in_files(&data_dir))
            .await
            .map_err(|_| start_failure(FAILED, &"the task broke down"))?
            .map_err(|error| start_failure(FAILED, &error))?;
    samples.add_to(&mut config);
    Ok(config)
}

/// The window gets a fixed sentence. The cause can hold paths of the home folder, so it is only
/// written down in the log.
#[cfg(feature = "samples")]
fn start_failure(message: &str, error: &dyn std::fmt::Display) -> ServiceError {
    tracing::error!(%error, "{message}");
    ServiceError::new(
        ErrorCode::Internal,
        format!("{message} The cause is in the log file of Mirno."),
    )
}
