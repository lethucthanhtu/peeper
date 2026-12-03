//! Owner: T8. camdeck-bridge-fake: scripted bridge for tests.
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use camdeck_bridge_testkit::fake::faults::{self, Faults};
use camdeck_bridge_testkit::fake::{Fixture, log, serve};
use clap::Parser;
use serde_json::json;

/// Reference camdeck-bridge/1 bridge with scripted devices and fault switches.
#[derive(Debug, Parser)]
#[command(name = "camdeck-bridge-fake", version)]
struct Args {
    /// Speak the protocol on stdin/stdout (the only transport).
    #[arg(long)]
    stdio: bool,
    /// Fake mode: send and accept `$/fake.*` notifications.
    #[arg(long)]
    fake: bool,
    /// Account fixture (JSON); defaults to the built-in copy of fake-account.json.
    #[arg(long)]
    fixture: Option<PathBuf>,
    /// Exit with code 3 after N inbound messages.
    #[arg(long, value_name = "N")]
    crash_after: Option<u64>,
    /// Stop reading and replying after `initialize`.
    #[arg(long)]
    hang: bool,
    /// Write garbage to stdout before the first response.
    #[arg(long)]
    stdout_garbage: bool,
    /// Print the token received by `account.connect` to stderr.
    #[arg(long)]
    leak_secret: bool,
    /// Delay every `$/ping` reply by 25 s.
    #[arg(long)]
    slow_ping: bool,
    /// Write the sorted environment variable names to stderr at startup.
    #[arg(long)]
    print_env: bool,
    /// Write 10 MB of `x` lines to stderr at startup.
    #[arg(long)]
    stderr_flood: bool,
    /// Answer every unknown notification with a -32601 error carrying `id: null`.
    #[arg(long)]
    reply_to_notifications: bool,
    /// Exit with a non-zero code instead of 0 when stdin is closed.
    #[arg(long)]
    crash_on_eof: bool,
    /// Answer `stream.open` with `kind: "pipe"` when the host offers a pipe name.
    #[arg(long)]
    stream_pipe: bool,
    /// Report `CONNECTED` and list devices only N ms after `account.connect`.
    #[arg(long, value_name = "N")]
    connect_delay_ms: Option<u64>,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    if !args.stdio {
        log("error", "--stdio is required", json!({}));
        return ExitCode::from(2);
    }
    let fixture = match &args.fixture {
        None => Fixture::default(),
        Some(path) => match Fixture::load(path) {
            Ok(f) => f,
            Err(e) => {
                log("error", "bad fixture", json!({"error": e.to_string()}));
                return ExitCode::from(2);
            }
        },
    };
    let mut stderr = std::io::stderr().lock();
    if args.print_env {
        let _ = faults::write_env_names(&mut stderr, std::env::vars_os().map(|(k, _)| k));
    }
    if args.stderr_flood {
        let _ = faults::write_stderr_flood(&mut stderr);
    }
    drop(stderr);
    let faults = Faults {
        fake: args.fake,
        crash_after: args.crash_after,
        hang: args.hang,
        stdout_garbage: args.stdout_garbage,
        leak_secret: args.leak_secret,
        slow_ping: args.slow_ping,
        reply_to_notifications: args.reply_to_notifications,
        crash_on_eof: args.crash_on_eof,
        stream_pipe: args.stream_pipe,
        connect_delay: args.connect_delay_ms.map(std::time::Duration::from_millis),
    };
    log("info", "fake bridge started", json!({"fake": faults.fake}));
    let exit = serve(tokio::io::stdin(), tokio::io::stdout(), faults, fixture).await;
    log(
        "info",
        "fake bridge exiting",
        json!({"reason": format!("{exit:?}")}),
    );
    // Exit at once: background tasks (PTZ timers, slow pings) must not keep the process up.
    std::process::exit(exit.code());
}
