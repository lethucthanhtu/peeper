//! `peeper-mcp.exe`: launched by an AI client, speaks MCP on stdin and stdout (ADR-0038).
//! Logs go to stderr only, never stdout, which carries the protocol.
//!
//! `peeper-mcp.exe --http --port <n> [--pipe <name>]` is the opt-in second mode (ADR-0047): Peeper
//! starts it, writes the token as one line on stdin and keeps stdin open; it serves MCP over HTTP
//! on `127.0.0.1:<n>` until stdin closes. `--pipe` names Peeper's pipe when the environment that
//! `CAMDECK_HOME` travels in is not passed on (Peeper starts it with a fixed environment). It exits with code 2 for a bad start (arguments or token)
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
    Http { port: u16, pipe: Option<String> },
}

const USAGE: &str = "usage: peeper-mcp [--stdio] [--http --port <n> [--pipe <name>]]";

/// Peeper starts this program through the bridge host, whose command line always begins with
/// `--stdio`; a leading `--stdio` is accepted and ignored in every mode.
fn parse_args(args: &[String]) -> Result<Mode, String> {
    let args = match args {
        [first, rest @ ..] if first == "--stdio" => rest,
        _ => args,
    };
    let (port, pipe) = match args {
        [] => return Ok(Mode::Stdio),
        [flag, port_flag, port] if flag == "--http" && port_flag == "--port" => (port, None),
        [flag, port_flag, port, pipe_flag, pipe]
            if flag == "--http" && port_flag == "--port" && pipe_flag == "--pipe" =>
        {
            (port, Some(pipe))
        }
        _ => return Err(USAGE.to_owned()),
    };
    let port = port
        .parse::<u16>()
        .ok()
        .filter(|p| *p != 0)
        .ok_or_else(|| "--port needs a number from 1 to 65535".to_owned())?;
    if let Some(pipe) = pipe
        && !peeper_mcp::is_peeper_pipe(pipe)
    {
        return Err("--pipe must be one of Peeper's pipe names".to_owned());
    }
    Ok(Mode::Http {
        port,
        pipe: pipe.cloned(),
    })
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
        Mode::Http { port, pipe } => run_http(port, pipe).await,
    }
}

fn link(pipe: Option<String>) -> Arc<Link> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_default();
    let name = pipe.unwrap_or_else(|| pipe_name_for(std::env::var_os("CAMDECK_HOME"), &exe_dir));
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

async fn run_http(port: u16, pipe: Option<String>) -> std::process::ExitCode {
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
        link(pipe),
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
    let server = PeeperMcp::new(link(None));

    // stdout is the protocol channel; a failure is reported on stderr.
    let service = server
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|e| io::Error::other(e.to_string()))
        .context("starting the MCP server")?;
    service.waiting().await.context("running the MCP server")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn no_arguments_mean_stdio() {
        assert!(matches!(parse_args(&[]), Ok(Mode::Stdio)));
    }

    #[test]
    fn http_needs_a_port_and_takes_an_optional_peeper_pipe() {
        assert!(matches!(
            parse_args(&args(&["--http", "--port", "49300"])),
            Ok(Mode::Http {
                port: 49300,
                pipe: None
            })
        ));
        let pipe = r"\\.\pipe\peeper-mcp-0123456789abcdef";
        match parse_args(&args(&["--http", "--port", "49300", "--pipe", pipe])) {
            Ok(Mode::Http { port, pipe: got }) => {
                assert_eq!(port, 49300);
                assert_eq!(got.as_deref(), Some(pipe));
            }
            _ => panic!("expected http mode"),
        }
    }

    #[test]
    fn a_leading_stdio_flag_is_ignored_in_every_mode() {
        assert!(matches!(parse_args(&args(&["--stdio"])), Ok(Mode::Stdio)));
        let pipe = r"\\.\pipe\peeper-mcp-0123456789abcdef";
        assert!(matches!(
            parse_args(&args(&["--stdio", "--http", "--port", "49300"])),
            Ok(Mode::Http {
                port: 49300,
                pipe: None
            })
        ));
        match parse_args(&args(&[
            "--stdio", "--http", "--port", "49300", "--pipe", pipe,
        ])) {
            Ok(Mode::Http { port, pipe: got }) => {
                assert_eq!(port, 49300);
                assert_eq!(got.as_deref(), Some(pipe));
            }
            _ => panic!("expected http mode"),
        }
    }

    #[test]
    fn only_a_leading_stdio_flag_is_ignored() {
        for bad in [
            vec!["--stdio", "--stdio"],
            vec!["--stdio", "--port", "49300"],
            vec!["--stdio", "--http"],
            vec!["--http", "--stdio", "--port", "49300"],
            vec!["--http", "--port", "49300", "--stdio"],
        ] {
            assert!(parse_args(&args(&bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn anything_else_is_refused() {
        for bad in [
            vec!["--http"],
            vec!["--http", "--port"],
            vec!["--http", "--port", "0"],
            vec!["--http", "--port", "65536"],
            vec!["--port", "49300"],
            vec!["--http", "--port", "49300", "--pipe", r"\\.\pipe\other"],
            vec!["--http", "--port", "49300", "--pipe"],
            vec!["--http", "--port", "49300", "--bind", "0.0.0.0"],
        ] {
            assert!(parse_args(&args(&bad)).is_err(), "{bad:?}");
        }
    }
}
