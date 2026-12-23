use tracing_subscriber::EnvFilter;

/// Variable that overrides the filter. The default shows warnings from dependencies and
/// information from Mirno. Row values, SQL text and credentials are never logged at those levels.
const FILTER_VARIABLE: &str = "MIRNO_LOG";
const DEFAULT_FILTER: &str = "warn,mirno_desktop=info,mirno_core=info,mirno_bridge=info";

pub fn init() {
    let filter =
        EnvFilter::try_from_env(FILTER_VARIABLE).unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));
    // A second initialisation (tests) is harmless.
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(filter)
        .try_init();
}
