//! `peeper-mcp.exe`: launched by an AI client, speaks MCP on stdin and stdout (ADR-0038).
//! Logs go to stderr only, never stdout, which carries the protocol.
//!
//! `peeper-mcp.exe --http --port <n>` is the opt-in second mode (ADR-0047): Peeper starts it,
//! writes the token as one line on stdin and keeps stdin open; it serves MCP over HTTP on
//! `127.0.0.1:<n>` until stdin closes. It exits with code 2 for a bad start (arguments or token)
//! and code 3 when the port cannot be taken.
#![deny(unsafe_code)]

#[allow(unsafe_code)]
mod bind;
#[allow(unsafe_code)]
mod owner;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use peeper_mcp::{Connector, Link, PeeperMcp, check_peer, pipe_name_for};
use rmcp::ServiceExt as _;
use secrecy::SecretString;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};
use tokio_util::sync::CancellationToken;

/// The exit code for a bad command line or token.
const EXIT_BAD_START: u8 = 2;
/// The exit code when the port is taken or cannot be bound.
const EXIT_PORT: u8 = 3;
/// The longest token line read from stdin.
const MAX_TOKEN_LINE: u64 = 512;

enum Mode {
    Stdio,
    Http { port: u16 },
}

fn parse_args(args: &[String]) -> Result<Mode, String> {
    match args {
        [] => Ok(Mode::Stdio),
        [flag, port_flag, port] if flag == "--http" && port_flag == "--port" => port
            .parse::<u16>()
            .ok()
            .filter(|p| *p != 0)
            .map(|port| Mode::Http { port })
            .ok_or_else(|| "--port needs a number from 1 to 65535".to_owned()),
        _ => Err("usage: peeper-mcp [--http --port <n>]".to_owned()),
    }
}

/// `ERROR_PIPE_BUSY`: every server instance is serving someone; try again in a moment.
const ERROR_PIPE_BUSY: i32 = 231;

fn connector(name: String, peeper_exe: PathBuf) -> Connector {
    Arc::new(move || {
        let name = name.clone();
        let peeper_exe = peeper_exe.clone();
        Box::pin(async move {
            use tokio::net::windows::named_pipe::ClientOptions;
            let mut tries = 0;
            loop {
                match ClientOptions::new().open(&name) {
                    Ok(client) => {
                        // Nothing is sent before the owner of the pipe is known to be Peeper.
                        check_peer(&owner::PipeOwner(&client), &peeper_exe)?;
                        return Ok(Box::new(client) as Box<dyn camdeck_mcp_proto::Duplex>);
                    }
                    Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && tries < 20 => {
                        tries += 1;
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    Err(e) => return Err(e),
                }
            }
        })
    })
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = match parse_args(&args) {
        Ok(mode) => mode,
        Err(why) => {
            eprintln!("peeper-mcp: {why}");
            return std::process::ExitCode::from(EXIT_BAD_START);
        }
    };
    match mode {
        Mode::Stdio => match run_stdio().await {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("peeper-mcp: {e:#}");
                std::process::ExitCode::FAILURE
            }
        },
        Mode::Http { port } => run_http(port).await,
    }
}

fn link() -> Arc<Link> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_default();
    let name = pipe_name_for(std::env::var_os("CAMDECK_HOME"), &exe_dir);
    let client = format!("peeper-mcp {}", env!("CARGO_PKG_VERSION"));
    Arc::new(Link::new(
        connector(name, exe_dir.join("peeper.exe")),
        client,
    ))
}

/// Reads the token Peeper hands over: one line on stdin, never an argument or a variable (a
/// command line can be read by every program of the user).
async fn read_token(stdin: &mut BufReader<tokio::io::Stdin>) -> Result<SecretString, String> {
    let mut line = String::new();
    let read = stdin
        .take(MAX_TOKEN_LINE)
        .read_line(&mut line)
        .await
        .map_err(|_| "could not read the token from stdin".to_owned())?;
    let token = line.trim().to_owned();
    if read == 0 || token.is_empty() {
        return Err("no token on stdin".to_owned());
    }
    if token.len() < peeper_mcp::http::MIN_TOKEN_LEN {
        return Err("the token on stdin is too short".to_owned());
    }
    Ok(SecretString::from(token))
}

async fn run_http(port: u16) -> std::process::ExitCode {
    let mut stdin = BufReader::new(tokio::io::stdin());
    let token = match read_token(&mut stdin).await {
        Ok(token) => token,
        Err(why) => {
            eprintln!("peeper-mcp: {why}");
            return std::process::ExitCode::from(EXIT_BAD_START);
        }
    };
    let listener = match bind::bind_exclusive(port).and_then(tokio::net::TcpListener::from_std) {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("peeper-mcp: the port could not be taken ({:?})", e.kind());
            return std::process::ExitCode::from(EXIT_PORT);
        }
    };
    eprintln!("peeper-mcp: http listening on 127.0.0.1:{port}");
    let cancel = CancellationToken::new();
    let parent_gone = cancel.clone();
    tokio::spawn(async move {
        // Peeper keeps stdin open for as long as it wants the server; closing it, or Peeper
        // dying, ends the server.
        let mut sink = Vec::new();
        let _ = stdin.read_to_end(&mut sink).await;
        parent_gone.cancel();
    });
    let served = peeper_mcp::http::serve(
        listener,
        link(),
        token,
        cancel,
        peeper_mcp::http::stderr_log(),
    )
    .await;
    match served {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("peeper-mcp: the HTTP server stopped ({:?})", e.kind());
            std::process::ExitCode::FAILURE
        }
    }
}

async fn run_stdio() -> anyhow::Result<()> {
    let server = PeeperMcp::new(link());

    // stdout is the protocol channel; a failure is reported on stderr.
    let service = server
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|e| io::Error::other(e.to_string()))
        .context("starting the MCP server")?;
    service.waiting().await.context("running the MCP server")?;
    Ok(())
}
