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
    Run,
    /// Print the D3D11 adapter and decoder profile support as JSON.
    Probe,
    /// Summarize reports and apply the ADR-0005 go/no-go table.
    Summarize,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Err(e) = s1::datadir::s1_dir() {
        eprintln!("error: data dir not writable: {e:#}");
        return ExitCode::from(1);
    }
    match cli.cmd {
        Cmd::Run | Cmd::Probe | Cmd::Summarize => {
            eprintln!("not implemented");
            ExitCode::from(2)
        }
    }
}
