//! `camdeck-bridge-imou --stdio [--fake --fixture <path>] [--data-dir <path>]`.
//!
//! Real mode communicates with the Imou Open Platform (`openapi.easy4ip.com`).
//! Fake mode (`--fake`) serves from a fixture file and never makes network calls.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use camdeck_bridge_imou::api::CloudApi;
use camdeck_bridge_imou::api::client::{HttpApi, install_crypto_provider};
use camdeck_bridge_imou::api::fake::{FakeApi, FakeFixture};
use camdeck_bridge_imou::log::log;
use camdeck_bridge_imou::rpc::{ServeOpts, serve};
use serde_json::json;

const USAGE: &str =
    "usage: camdeck-bridge-imou --stdio [--fake --fixture <path>] [--data-dir <path>]";

struct Args {
    fake: bool,
    fixture: Option<PathBuf>,
    data_dir: Option<PathBuf>,
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut stdio = false;
    let mut parsed = Args {
        fake: false,
        fixture: None,
        data_dir: None,
    };
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--stdio" => stdio = true,
            "--fake" => parsed.fake = true,
            "--fixture" => {
                parsed.fixture = Some(args.next().ok_or("--fixture needs a path")?.into());
            }
            "--data-dir" => {
                parsed.data_dir = Some(args.next().ok_or("--data-dir needs a path")?.into());
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if !stdio {
        return Err("--stdio is required".into());
    }
    if parsed.fake && parsed.fixture.is_none() {
        return Err("--fake needs --fixture <path>".into());
    }
    Ok(parsed)
}

fn build_api(args: &Args) -> Result<Arc<dyn CloudApi>, String> {
    if args.fake {
        let path = args
            .fixture
            .as_ref()
            .ok_or("--fake needs --fixture <path>")?;
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read fixture: {}", e.kind()))?;
        let fixture = FakeFixture::from_json(&text)?;
        Ok(Arc::new(FakeApi::from_fixture(fixture)))
    } else {
        install_crypto_provider();
        let api = HttpApi::new().map_err(|e| format!("cannot start HTTP client: {e}"))?;
        Ok(Arc::new(api))
    }
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse_args(argv.into_iter()) {
        Ok(args) => args,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            log("error", "startup failed", json!({ "error": e.to_string() }));
            return ExitCode::from(1);
        }
    };

    rt.block_on(async {
        // One line per start, so a missing line in the bridge log means the log is not being
        // written (the host warns in the app log when that happens), not that nothing ran.
        log(
            "info",
            "bridge started",
            json!({ "version": env!("CARGO_PKG_VERSION"), "fake": args.fake }),
        );
        let api = match build_api(&args) {
            Ok(api) => api,
            Err(e) => {
                log("error", "startup failed", json!({ "error": e }));
                return ExitCode::from(1);
            }
        };

        let opts = ServeOpts {
            fake: args.fake,
            data_dir: args.data_dir,
        };

        serve(tokio::io::stdin(), tokio::io::stdout(), api, opts).await;
        ExitCode::SUCCESS
    })
}
