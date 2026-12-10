//! `peeper-stitch`: the out-of-process panorama stitcher (ADR-0046, ADR-0064 helper rules).
//!
//! It reads versioned JSON-lines requests on stdin and writes replies on stdout. It has no
//! network code, never opens a camera, reads pictures only from the scan folder a request names,
//! stops a job after a time limit and exits when it has been idle for a while. Options for the
//! limits exist for tests: `--job-timeout-ms N` and `--idle-ms N`.

use std::io::BufRead;
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::Duration;

use camdeck_pano::stitch::service::{ServeConfig, serve};

fn main() -> ExitCode {
    let cfg = match config_from_args(std::env::args().skip(1)) {
        Ok(cfg) => cfg,
        Err(message) => {
            eprintln!("peeper-stitch: {message}");
            return ExitCode::from(2);
        }
    };
    let (tx, rx) = mpsc::channel();
    // The reader thread ends with the process: a blocked stdin read cannot be interrupted, and
    // the helper exits as soon as `serve` returns.
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    match serve(&rx, &mut std::io::stdout().lock(), &cfg) {
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("peeper-stitch: cannot write replies: {e}");
            ExitCode::FAILURE
        }
    }
}

fn config_from_args(args: impl Iterator<Item = String>) -> Result<ServeConfig, String> {
    let mut cfg = ServeConfig::default();
    let mut args = args;
    while let Some(flag) = args.next() {
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        let millis: u64 = value
            .parse()
            .map_err(|_| format!("{flag} needs a number of milliseconds"))?;
        match flag.as_str() {
            "--job-timeout-ms" => cfg.job_timeout = Duration::from_millis(millis),
            "--idle-ms" => cfg.idle_timeout = Duration::from_millis(millis),
            _ => return Err(format!("unknown option {flag}")),
        }
    }
    Ok(cfg)
}
