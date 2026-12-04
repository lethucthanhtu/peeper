//! `camdeck-bridge-ezviz --stdio [--fake --fixture <path>] [--data-dir <path>]`.
//!
//! Real mode talks to the EZVIZ cloud. Fake mode (`--fake`) answers from a fixture file and
//! never opens a socket; the conformance runner uses it.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use camdeck_bridge_ezviz::api::CloudApi;
use camdeck_bridge_ezviz::api::fake::{FakeApi, FakeFixture};
use camdeck_bridge_ezviz::api::http::{HttpApi, install_crypto_provider};
use camdeck_bridge_ezviz::fake_helper;
use camdeck_bridge_ezviz::log::log;
use camdeck_bridge_ezviz::rpc::{ServeOpts, serve};
use camdeck_bridge_ezviz::stream::HelperCmd;
use serde_json::json;

const USAGE: &str =
    "usage: camdeck-bridge-ezviz --stdio [--fake --fixture <path>] [--data-dir <path>]";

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
        let api = HttpApi::new().map_err(|e| format!("cannot start the HTTP client: {e}"))?;
        Ok(Arc::new(api))
    }
}

/// The media helper this process spawns: the bridge itself in `--fake` mode (hidden first
/// argument `--fake-helper`), else `ezviz-cas.exe` next to the bridge executable.
fn helper_cmd(fake: bool) -> Option<HelperCmd> {
    let exe = std::env::current_exe().ok()?;
    if fake {
        Some(HelperCmd::fake(exe))
    } else if cfg!(windows) {
        Some(HelperCmd::real(exe.with_file_name("ezviz-cas.exe")))
    } else {
        // `ezviz-cas.exe` is a Windows program: elsewhere live video says "not supported".
        None
    }
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.first().map(String::as_str) == Some("--fake-helper") {
        return ExitCode::from(fake_helper::run(&argv[1..]) as u8);
    }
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
            log("error", "startup failed", json!({"error": e.to_string()}));
            return ExitCode::from(1);
        }
    };
    rt.block_on(async {
        // One line per start, so a missing line in the bridge log means the log is not being
        // written (the host warns in the app log when that happens), not that nothing ran.
        log(
            "info",
            "bridge started",
            json!({"version": env!("CARGO_PKG_VERSION"), "fake": args.fake}),
        );
        let api = match build_api(&args) {
            Ok(api) => api,
            Err(e) => {
                log("error", "startup failed", json!({"error": e}));
                return ExitCode::from(1);
            }
        };
        let opts = ServeOpts {
            fake: args.fake,
            data_dir: args.data_dir,
            helper: helper_cmd(args.fake),
        };
        serve(tokio::io::stdin(), tokio::io::stdout(), api, opts).await;
        // Stdin is a blocking reader on its own thread; exit instead of waiting for the
        // runtime to wind it down (the bridge must be gone within 3 s of EOF).
        std::process::exit(0);
    })
}
