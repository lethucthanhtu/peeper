//! Owner: T12. camdeck-bridge-conformance: runs the conformance checks against a bridge.
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use camdeck_bridge_testkit::conformance::{self, Ctx};
use clap::Parser;

/// Runs the camdeck-bridge/1 conformance checks (bp §13) against a bridge executable.
#[derive(Parser, Debug)]
#[command(name = "camdeck-bridge-conformance", version)]
struct Args {
    /// The bridge executable; it is started with `--stdio --fake ... --fixture <fixture>`.
    #[arg(long)]
    bridge: PathBuf,
    /// The fake-account fixture holding the login field values.
    #[arg(long)]
    fixture: PathBuf,
    /// Run only this check (1 to the number of checks).
    #[arg(long, value_parser = clap::value_parser!(u8).range(1..=conformance::checks::CHECK_COUNT as i64))]
    only: Option<u8>,
    /// An extra argument for the bridge; repeat for several.
    #[arg(long = "bridge-arg", allow_hyphen_values = true)]
    bridge_arg: Vec<String>,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    let ctx = match Ctx::new(args.bridge, args.fixture, args.bridge_arg) {
        Ok(ctx) => ctx,
        Err(e) => {
            eprintln!("camdeck-bridge-conformance: {e}");
            return ExitCode::from(2);
        }
    };
    let outcomes = conformance::run(&ctx, args.only).await;
    for outcome in &outcomes {
        println!("{outcome}");
    }
    if !outcomes.is_empty() && outcomes.iter().all(|o| o.pass) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
