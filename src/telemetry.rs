use tracing::level_filters::LevelFilter;
use tracing_subscriber::{EnvFilter, fmt, prelude::*};

pub fn init() -> impl Drop {
    // stdout for human consumption
    let stdout_layer = fmt::layer()
        .with_writer(std::io::stdout)
        .compact()
        .with_filter(EnvFilter::from_default_env()); // honors RUST_LOG

    // File layer with JSON for machines
    let file_appender = tracing_appender::rolling::daily("logs/", "rolling.log");
    let (non_blocking_file, _guard) = tracing_appender::non_blocking(file_appender);

    let file_layer = fmt::layer()
        .with_writer(non_blocking_file)
        .json()
        .with_ansi(false)
        .with_filter(LevelFilter::INFO);

    tracing_subscriber::registry()
        .with(stdout_layer)
        .with(file_layer)
        .with(EnvFilter::from_default_env())
        .init();

    _guard
}
