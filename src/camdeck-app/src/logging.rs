//! Owner: T20a. Tracing setup with daily rotation (arch §7.2).
//!
//! Every URL is logged through the core [`camdeck_core::redact::Redacted`] wrapper; there is
//! no second redaction helper in this crate.

use std::io::Write;

use camdeck_config::paths::DataDir;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// Level filter precedence: a valid `CAMDECK_LOG` value, then a valid `level`, else `"info"`.
///
/// `env` is the raw value of `CAMDECK_LOG` (`None` when the variable is unset). A value that
/// does not parse as an `EnvFilter` directive is skipped, so a broken environment variable
/// falls through to the next source instead of silencing the log.
pub fn filter_directive(env: Option<&str>, level: Option<&str>) -> String {
    for candidate in [env, level] {
        if let Some(text) = candidate.filter(|t| EnvFilter::try_new(*t).is_ok()) {
            return text.to_owned();
        }
    }
    "info".to_owned()
}

/// Installs the global subscriber: daily files `camdeck.YYYY-MM-DD.log` under
/// `<DataDir>\logs`, at most 7 kept, without ANSI colour codes.
///
/// Filter precedence is `CAMDECK_LOG`, then `level`, then `"info"`.
///
/// The returned guard flushes the non-blocking writer on drop; the caller must keep it for
/// the whole process lifetime. When the log directory cannot be created or the appender
/// fails to open, logging falls back to a sink that prints one line to stderr and drops the
/// rest — startup never panics over logging. A subscriber already installed by an earlier
/// call is left in place and the guard is still returned.
pub fn init(dir: &DataDir, level: Option<&str>) -> tracing_appender::non_blocking::WorkerGuard {
    let logs = dir.logs();
    let directive = filter_directive(std::env::var("CAMDECK_LOG").ok().as_deref(), level);
    let filter = EnvFilter::try_new(&directive).unwrap_or_else(|_| EnvFilter::new("info"));

    match open_appender(&logs) {
        Ok(appender) => {
            let (writer, guard) = tracing_appender::non_blocking(appender);
            install(filter, writer);
            guard
        }
        Err(source) => {
            eprintln!("logging disabled, cannot open {}: {source}", logs.display());
            let (writer, guard) = tracing_appender::non_blocking(std::io::sink());
            install(filter, writer);
            guard
        }
    }
}

/// Creates the log directory and the daily rolling appender.
fn open_appender(
    logs: &std::path::Path,
) -> Result<tracing_appender::rolling::RollingFileAppender, std::io::Error> {
    std::fs::create_dir_all(logs)?;
    tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("camdeck")
        .filename_suffix("log")
        .max_log_files(7)
        .build(logs)
        .map_err(|e| std::io::Error::other(e.to_string()))
}

/// Sets the process-wide subscriber, ignoring an already-installed one.
fn install<W>(filter: EnvFilter, writer: W)
where
    W: for<'a> tracing_subscriber::fmt::MakeWriter<'a> + Send + Sync + 'static,
{
    let layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(writer);
    if let Err(err) = tracing_subscriber::registry()
        .with(filter)
        .with(layer)
        .try_init()
        && !already_initialized(&err)
    {
        let _ = writeln!(std::io::stderr(), "logging disabled: {err}");
    }
}

/// `try_init` reports a subscriber installed earlier as an error; that is not a failure here.
fn already_initialized(err: &(dyn std::error::Error + 'static)) -> bool {
    err.to_string().contains("already")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_env_beats_level() {
        assert_eq!(filter_directive(Some("debug"), Some("warn")), "debug");
    }

    #[test]
    fn filter_level_used_when_env_absent() {
        assert_eq!(filter_directive(None, Some("warn")), "warn");
    }

    #[test]
    fn filter_invalid_env_falls_through_to_level() {
        assert_eq!(
            filter_directive(Some("camdeck=bogus"), Some("warn")),
            "warn"
        );
    }

    #[test]
    fn filter_invalid_level_falls_back_to_info() {
        assert_eq!(filter_directive(None, Some("camdeck=bogus")), "info");
    }

    #[test]
    fn filter_defaults_to_info() {
        assert_eq!(filter_directive(None, None), "info");
    }

    #[test]
    fn log_files_land_in_data_dir_logs() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = DataDir::resolve(Some(tmp.path().into()), std::path::Path::new("E:\\unused"));
        let guard = init(&dir, Some("info"));
        tracing::info!("hello");
        drop(guard);

        let names: Vec<String> = std::fs::read_dir(dir.logs())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names.iter().any(|n| n.starts_with("camdeck")),
            "expected a camdeck log file in {}, found {names:?}",
            dir.logs().display()
        );
    }
}
