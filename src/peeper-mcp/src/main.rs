//! `peeper-mcp.exe`: launched by an AI client, speaks MCP on stdin and stdout (ADR-0035).
//! Logs go to stderr only, never stdout, which carries the protocol.
#![deny(unsafe_code)]

#[allow(unsafe_code)]
mod owner;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use peeper_mcp::{Connector, Link, PeeperMcp, check_peer, pipe_name_for};
use rmcp::ServiceExt as _;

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
async fn main() -> anyhow::Result<()> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_default();
    let name = pipe_name_for(std::env::var_os("CAMDECK_HOME"), &exe_dir);
    let client = format!("peeper-mcp {}", env!("CARGO_PKG_VERSION"));
    let link = Arc::new(Link::new(
        connector(name, exe_dir.join("peeper.exe")),
        client,
    ));
    let server = PeeperMcp::new(link);

    // stdout is the protocol channel; a failure is reported on stderr.
    let service = server
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|e| io::Error::other(e.to_string()))
        .context("starting the MCP server")?;
    service.waiting().await.context("running the MCP server")?;
    Ok(())
}
