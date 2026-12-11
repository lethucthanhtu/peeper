//! `peeper-stitch`: the out-of-process panorama stitcher (ADR-0046, ADR-0064 helper rules).
//!
//! It reads versioned JSON-lines requests on stdin and writes replies on stdout. It has no
//! network code, never opens a camera, reads pictures only from the scan folder a request names,
//! stops a job after a time limit and exits when it has been idle for a while. Options for the
//! limits exist for tests: `--job-timeout-ms N` and `--idle-ms N`.
//!
//! `peeper-stitch build3d` runs one 3D site map first build instead (ADR-0073): it reads one
//! request in the `build3d` protocol, writes progress lines and one result line, and exits.
//! It takes the same options.

use std::process::ExitCode;
use std::time::Duration;

use camdeck_pano::build3d::{Build3dConfig, Pipeline, serve_one};
use camdeck_pano::protocol::build3d::SUBCOMMAND;
use camdeck_pano::stitch::service::{ServeConfig, input_queue, read_lines, serve};

/// The limits the command line may change.
#[derive(Default)]
struct Limits {
    job_timeout: Option<Duration>,
    idle_timeout: Option<Duration>,
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1).peekable();
    let build3d = args.next_if(|a| a == SUBCOMMAND).is_some();
    let limits = match limits_from_args(args) {
        Ok(limits) => limits,
        Err(message) => {
            eprintln!("peeper-stitch: {message}");
            return ExitCode::from(2);
        }
    };
    let (tx, rx) = input_queue();
    // The reader thread ends with the process: a blocked stdin read cannot be interrupted, and
    // the helper exits as soon as serving returns.
    std::thread::spawn(move || {
        read_lines(std::io::stdin().lock(), &tx);
    });
    let out = &mut std::io::stdout().lock();
    let served = if build3d {
        let defaults = Build3dConfig::default();
        let cfg = Build3dConfig {
            job_timeout: limits.job_timeout.unwrap_or(defaults.job_timeout),
            idle_timeout: limits.idle_timeout.unwrap_or(defaults.idle_timeout),
            ..defaults
        };
        serve_one(&rx, out, &cfg, &Pipeline::first_build())
    } else {
        let defaults = ServeConfig::default();
        let cfg = ServeConfig {
            job_timeout: limits.job_timeout.unwrap_or(defaults.job_timeout),
            idle_timeout: limits.idle_timeout.unwrap_or(defaults.idle_timeout),
            ..defaults
        };
        serve(&rx, out, &cfg).map(drop)
    };
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("peeper-stitch: cannot write replies: {e}");
            ExitCode::FAILURE
        }
    }
}

fn limits_from_args(args: impl Iterator<Item = String>) -> Result<Limits, String> {
    let mut limits = Limits::default();
    let mut args = args;
    while let Some(flag) = args.next() {
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        let millis: u64 = value
            .parse()
            .map_err(|_| format!("{flag} needs a number of milliseconds"))?;
        match flag.as_str() {
            "--job-timeout-ms" => limits.job_timeout = Some(Duration::from_millis(millis)),
            "--idle-ms" => limits.idle_timeout = Some(Duration::from_millis(millis)),
            _ => return Err(format!("unknown option {flag}")),
        }
    }
    Ok(limits)
}
