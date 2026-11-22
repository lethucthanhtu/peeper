use clap::{Parser, Subcommand};
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "s1", about = "Spike S1: decode/render RAM gate")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Measure one configuration and write a JSON report.
    Run(RunCli),
    /// Print the D3D11 adapter and decoder profile support as JSON.
    Probe,
    /// Summarize reports and apply the ADR-0005 go/no-go table.
    Summarize,
}

#[derive(clap::Args)]
struct RunCli {
    /// h264 | h265
    #[arg(long)]
    codec: String,
    /// hw | cpu
    #[arg(long)]
    decode: String,
    #[arg(long, default_value_t = 0)]
    knob_level: u8,
    #[arg(long, default_value_t = 2)]
    cpu_threads: u32,
    /// Seconds after live.
    #[arg(long, default_value_t = 75)]
    duration: u64,
    #[arg(long)]
    label: Option<String>,
    #[arg(long)]
    report: std::path::PathBuf,
}

/// Exit codes: 0 report written without error, 2 report written with an error, 1 nothing written.
fn run(c: RunCli) -> ExitCode {
    use s1::decode::{DecodeMode, Knobs, TileSize};
    let mode = match c.decode.as_str() {
        "hw" => DecodeMode::Hw,
        "cpu" => DecodeMode::Cpu,
        other => {
            eprintln!("error: --decode must be hw or cpu, got {other}");
            return ExitCode::from(1);
        }
    };
    if !matches!(c.codec.as_str(), "h264" | "h265") {
        eprintln!("error: --codec must be h264 or h265");
        return ExitCode::from(1);
    }
    let knobs = match Knobs::for_level(c.knob_level, c.cpu_threads) {
        Ok(k) => k,
        Err(e) => {
            eprintln!("error: {e:#}");
            return ExitCode::from(1);
        }
    };
    let label = c
        .label
        .unwrap_or_else(|| format!("{}-{}-k{}", c.decode, c.codec, c.knob_level));
    let args = s1::app::RunArgs {
        label,
        mode,
        codec: c.codec,
        knobs,
        tile: TileSize::default(),
        duration_s: c.duration,
        report: c.report,
    };
    match s1::app::run_ui(args) {
        Ok(r) => match &r.error {
            None => ExitCode::SUCCESS,
            Some(e) => {
                eprintln!("run error: {e}");
                ExitCode::from(2)
            }
        },
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(1)
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Err(e) = s1::datadir::s1_dir() {
        eprintln!("error: data dir not writable: {e:#}");
        return ExitCode::from(1);
    }
    match cli.cmd {
        Cmd::Run(c) => run(c),
        Cmd::Probe => match probe() {
            Ok(json) => {
                println!("{json}");
                ExitCode::from(0)
            }
            Err(e) => {
                eprintln!("error: {e:#}");
                ExitCode::from(3)
            }
        },
        Cmd::Summarize => {
            eprintln!("not implemented");
            ExitCode::from(2)
        }
    }
}

fn probe() -> anyhow::Result<String> {
    let gpu = s1::decode::d3d11::create_device()?;
    let profiles = s1::decode::d3d11::probe_profiles(&gpu, 2560, 1440);
    Ok(serde_json::to_string(&serde_json::json!({
        "adapter": &gpu.adapter,
        "profiles": profiles,
    }))?)
}
