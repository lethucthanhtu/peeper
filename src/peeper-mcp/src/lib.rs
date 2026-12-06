//! `peeper-mcp`: the stdio MCP server that lets an AI agent use the running Peeper (ADR-0038).
//!
//! The AI client (Claude Code, Claude Desktop, Cursor) launches `peeper-mcp.exe` and speaks MCP over
//! stdin and stdout. Every tool call is forwarded, as one JSON line, to Peeper over a named pipe
//! only the same Windows user can open ([`camdeck_mcp_proto`]). Peeper decides what is allowed
//! (Settings > Advanced), does the work and answers. This process holds no camera, no credential
//! and opens no network socket.
#![forbid(unsafe_code)]

pub mod http;

use std::ffi::OsString;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use camdeck_mcp_proto::{
    Call, Duplex, ErrorCode, Failure, MAX_REPLY_LINE, PROTOCOL, Reply, Request, Response,
    read_frame, write_frame,
};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ErrorData as McpError, ServerHandler, schemars, tool, tool_handler, tool_router};
use serde::Deserialize;
use tokio::io::{BufReader, ReadHalf, WriteHalf};
use tokio::sync::Mutex;

/// How long one tool call may wait for Peeper (a snapshot can take a few seconds to start a stream).
const CALL_TIMEOUT: Duration = Duration::from_secs(30);

/// The pipe of the Peeper installed next to `exe_dir`, or of the one using `CAMDECK_HOME`.
///
/// Same rule as Peeper's data folder (`CAMDECK_HOME`, else `<exe dir>\data`), so a portable copy
/// with its own data folder is reached by its own `peeper-mcp.exe`.
pub fn pipe_name_for(env_home: Option<OsString>, exe_dir: &Path) -> String {
    let root: PathBuf = match env_home {
        Some(h) if !h.is_empty() => PathBuf::from(h),
        _ => exe_dir.join("data"),
    };
    camdeck_mcp_proto::pipe_name(&camdeck_mcp_proto::data_dir_hash16(&root))
}

/// `true` for a pipe name of the form `\\.\pipe\peeper-mcp-<hex>`, the only pipes `--pipe` accepts.
pub fn is_peeper_pipe(name: &str) -> bool {
    name.strip_prefix(r"\\.\pipe\peeper-mcp-")
        .is_some_and(|hash| !hash.is_empty() && hash.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Opens one connection to Peeper. Boxed so tests can hand out in-memory streams.
pub type Connector = Arc<
    dyn Fn() -> Pin<Box<dyn Future<Output = io::Result<Box<dyn Duplex>>> + Send>> + Send + Sync,
>;

/// Who is on the other end of the pipe, as far as the operating system says.
pub trait Peer {
    /// The full path of the program that created the pipe.
    fn image_path(&self) -> io::Result<PathBuf>;
}

/// The error a connector returns when the program on the pipe is not the installed Peeper.
#[derive(Debug)]
pub struct WrongServer(pub String);

impl std::fmt::Display for WrongServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for WrongServer {}

/// A path with every spelling difference removed: real (canonical) form when the file exists,
/// no `\\?\` prefix, lower case.
fn normal(path: &Path) -> String {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = real.to_string_lossy();
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_lowercase()
}

/// Trusts the pipe only when its owner is `expected_exe` (the `peeper.exe` next to this program).
/// Anything else, or an owner that cannot be read, is refused: a look-alike server must not get
/// tool calls, camera names or pictures.
pub fn check_peer(peer: &dyn Peer, expected_exe: &Path) -> io::Result<()> {
    let wrong = |why: &str| io::Error::other(WrongServer(why.to_owned()));
    let image = peer.image_path().map_err(|_| {
        wrong("Could not tell which program owns Peeper's pipe, so it was not trusted.")
    })?;
    if normal(&image) == normal(expected_exe) {
        Ok(())
    } else {
        Err(wrong(
            "The program on Peeper's pipe is not the peeper.exe installed next to peeper-mcp.exe, so it was not trusted.",
        ))
    }
}

struct Conn {
    reader: BufReader<ReadHalf<Box<dyn Duplex>>>,
    writer: WriteHalf<Box<dyn Duplex>>,
    last_used: Instant,
}

/// The connection to Peeper. Calls go one at a time; a dead connection is replaced on the next call.
pub struct Link {
    connect: Connector,
    client: String,
    conn: Mutex<Option<Conn>>,
    next_id: AtomicU64,
    /// A connection idle for longer than this is replaced before use: Peeper closes idle ones.
    reuse_limit: Duration,
}

impl Link {
    pub fn new(connect: Connector, client: impl Into<String>) -> Link {
        Link {
            connect,
            client: client.into(),
            conn: Mutex::new(None),
            next_id: AtomicU64::new(1),
            // Peeper closes a connection after `IDLE_SECS`; leave it a minute of margin.
            reuse_limit: Duration::from_secs(camdeck_mcp_proto::IDLE_SECS - 60),
        }
    }

    /// Replaces the idle limit (tests).
    #[must_use]
    pub fn with_reuse_limit(mut self, limit: Duration) -> Link {
        self.reuse_limit = limit;
        self
    }

    /// Sends one call and waits for the answer.
    ///
    /// A connection that turns out to be dead (Peeper restarted) is replaced and the call sent
    /// again, but only for tools that read. A tool that changes something, such as a PTZ move, may
    /// already have run, so it is never sent twice: the agent gets an error and decides.
    pub async fn call(&self, call: Call) -> Result<Reply, Failure> {
        let mut slot = self.conn.lock().await;
        if slot
            .as_ref()
            .is_some_and(|c| c.last_used.elapsed() >= self.reuse_limit)
        {
            // Nothing has been sent on it yet, so replacing it is not a retry.
            *slot = None;
        }
        for attempt in 0..2 {
            let reused = slot.is_some();
            if slot.is_none() {
                *slot = Some(self.open().await?);
            }
            let Some(conn) = slot.as_mut() else {
                return Err(down());
            };
            match tokio::time::timeout(CALL_TIMEOUT, self.exchange(conn, call.clone())).await {
                Ok(Ok(response)) => {
                    conn.last_used = Instant::now();
                    return response.into_result();
                }
                Ok(Err(_)) | Err(_) => {
                    *slot = None;
                    // A connection left over from before Peeper restarted fails at once: try a
                    // fresh one, for a read-only call. A fresh one that fails is a real failure.
                    if !reused || attempt == 1 || !call.is_read_only() {
                        return Err(Failure::new(
                            ErrorCode::Timeout,
                            if call.is_read_only() {
                                "Peeper did not answer. It may have been closed or is busy; try again."
                            } else {
                                "Peeper did not answer, so it is not known whether the action ran. Check with list_cameras or app_status before trying again."
                            },
                        ));
                    }
                }
            }
        }
        Err(down())
    }

    async fn open(&self) -> Result<Conn, Failure> {
        let stream = (self.connect)().await.map_err(|e| {
            if let Some(wrong) = e.get_ref().and_then(|i| i.downcast_ref::<WrongServer>()) {
                Failure::new(ErrorCode::Unavailable, wrong.0.clone())
            } else if e.kind() == io::ErrorKind::PermissionDenied {
                Failure::new(
                    ErrorCode::Unavailable,
                    "Peeper is running under a different Windows user, so it cannot be reached.",
                )
            } else {
                down()
            }
        })?;
        let (r, w) = tokio::io::split(stream);
        let mut conn = Conn {
            reader: BufReader::new(r),
            writer: w,
            last_used: Instant::now(),
        };
        let hello = Call::Hello {
            client: self.client.clone(),
            protocol: PROTOCOL,
        };
        let answer = tokio::time::timeout(CALL_TIMEOUT, self.exchange(&mut conn, hello))
            .await
            .map_err(|_| down())?
            .map_err(|_| down())?;
        match answer.into_result()? {
            Reply::Hello { protocol, .. } if protocol <= PROTOCOL => Ok(conn),
            _ => Err(Failure::new(
                ErrorCode::Unavailable,
                "This peeper-mcp is older than Peeper. Update Peeper's files together.",
            )),
        }
    }

    async fn exchange(&self, conn: &mut Conn, call: Call) -> io::Result<Response> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        write_frame(&mut conn.writer, &Request { id, call }).await?;
        loop {
            let response: Response = read_frame(&mut conn.reader, MAX_REPLY_LINE)
                .await?
                .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
            // Anything not for this call is a late answer to an abandoned one.
            if response.id == id {
                return Ok(response);
            }
        }
    }
}

fn down() -> Failure {
    Failure::new(
        ErrorCode::Unavailable,
        "Peeper is not running, or its AI agent access is off. Start Peeper and turn on Settings > Advanced > \"Allow AI agents (MCP)\", then try again.",
    )
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CameraArg {
    /// The camera's `id` from `list_cameras` (looks like `cam-0123456789`). A display name also works when it is unique.
    pub camera: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct AlarmsArgs {
    /// How many of the newest alarms to return, 1 to 50. Default 10.
    pub limit: Option<u32>,
    /// Attach the picture of each alarm that has one. Default true.
    pub pictures: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct LayoutArgs {
    /// Tiles per page: 1, 4, 9 or 16.
    pub grid: Option<u32>,
    /// Page to show, starting at 1.
    pub page: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RecordingArgs {
    /// The camera's `id` from `list_cameras`.
    pub camera: String,
    /// true to start recording, false to stop.
    pub on: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct OnArg {
    /// true to turn on, false to turn off.
    pub on: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DetectionArgs {
    /// The camera's `id` from `list_cameras`.
    pub camera: String,
    /// true to turn Peeper's local detection on for this camera, false to turn it off.
    pub on: bool,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct PtzMoveArgs {
    /// The camera's `id` from `list_cameras`; it must have `ptz: true`.
    pub camera: String,
    /// Pan from -1 (left) to 1 (right). Default 0.
    pub pan: Option<f32>,
    /// Tilt from -1 (down) to 1 (up). Default 0.
    pub tilt: Option<f32>,
    /// Zoom from -1 (out) to 1 (in). Default 0.
    pub zoom: Option<f32>,
    /// How long to move, in milliseconds, 50 to 5000. The camera stops by itself afterwards. Default 500.
    pub duration_ms: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct PtzGotoArgs {
    /// The camera's `id` from `list_cameras`; it must have `ptz: true`.
    pub camera: String,
    /// Name of a saved preset, as listed in `presets` by `list_cameras`.
    pub preset: String,
}

/// The MCP server: one method per tool.
#[derive(Clone)]
pub struct PeeperMcp {
    link: Arc<Link>,
    tool_router: ToolRouter<PeeperMcp>,
}

const INSTRUCTIONS: &str = "Peeper is a camera viewer for Windows. These tools read and control the running Peeper on this PC. \
Cameras are named by display name and an opaque id: call list_cameras first, then pass an id to the other tools. \
Reading tools need Settings > Advanced > \"Allow AI agents (MCP)\". Tools that change something (open a camera, layout, recording, Eco mode, detection, PTZ) also need \
\"Let AI agents control Peeper\". If a tool says access is off, tell the user which switch to turn on; do not try to work around it.";

#[tool_router]
impl PeeperMcp {
    pub fn new(link: Arc<Link>) -> Self {
        PeeperMcp {
            link,
            tool_router: Self::tool_router(),
        }
    }

    async fn run(&self, call: Call) -> Result<CallToolResult, McpError> {
        Ok(match self.link.call(call).await {
            Ok(reply) => render(reply),
            Err(f) => CallToolResult::error(vec![ContentBlock::text(format!(
                "{} ({})",
                f.message,
                code_name(f.code)
            ))]),
        })
    }

    #[tool(
        description = "Peeper's version, whether Eco mode is on, how many cameras there are, how many are live or recording, the current layout and page, and how many AI agents are connected.",
        annotations(read_only_hint = true)
    )]
    async fn app_status(&self) -> Result<CallToolResult, McpError> {
        self.run(Call::AppStatus).await
    }

    #[tool(
        description = "List the cameras with their state (live, connecting, reconnecting, paused, sign_in_needed, unavailable, offline, stopped), whether each is recording, its local detection mode, whether it has PTZ and which presets, and which page it is on. Gives display names and opaque ids; never serial numbers or addresses.",
        annotations(read_only_hint = true)
    )]
    async fn list_cameras(&self) -> Result<CallToolResult, McpError> {
        self.run(Call::ListCameras).await
    }

    #[tool(
        description = "Take a picture from a camera right now and return it as a JPEG image. The camera must be live in Peeper (or reachable for a still).",
        annotations(read_only_hint = true)
    )]
    async fn snapshot(
        &self,
        Parameters(a): Parameters<CameraArg>,
    ) -> Result<CallToolResult, McpError> {
        self.run(Call::Snapshot { camera: a.camera }).await
    }

    #[tool(
        description = "The newest alarms and notifications (motion, person, vehicle, ...) with the camera name, kind, time and, when available, the picture.",
        annotations(read_only_hint = true)
    )]
    async fn recent_alarms(
        &self,
        Parameters(a): Parameters<AlarmsArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.run(Call::RecentAlarms {
            limit: a.limit.unwrap_or(10).clamp(1, 50),
            pictures: a.pictures.unwrap_or(true),
        })
        .await
    }

    #[tool(
        description = "Show a camera in Peeper's main window: bring the window forward, go to the page the camera is on and open it. Needs control.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn focus_camera(
        &self,
        Parameters(a): Parameters<CameraArg>,
    ) -> Result<CallToolResult, McpError> {
        self.run(Call::FocusCamera { camera: a.camera }).await
    }

    #[tool(
        description = "Change the main window's layout: tiles per page (1, 4, 9 or 16) and/or the page number. Give at least one. Needs control.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn set_layout(
        &self,
        Parameters(a): Parameters<LayoutArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.run(Call::SetLayout {
            grid: a.grid,
            page: a.page,
        })
        .await
    }

    #[tool(
        description = "Start or stop recording a camera to a video file on this PC. Starting needs the camera to be live. Needs control.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn recording(
        &self,
        Parameters(a): Parameters<RecordingArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.run(Call::Recording {
            camera: a.camera,
            on: a.on,
        })
        .await
    }

    #[tool(
        description = "Whether Eco mode (low CPU and power use) is on.",
        annotations(read_only_hint = true)
    )]
    async fn get_eco_mode(&self) -> Result<CallToolResult, McpError> {
        self.run(Call::GetEco).await
    }

    #[tool(
        description = "Turn Eco mode on or off. Needs control.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn set_eco_mode(
        &self,
        Parameters(a): Parameters<OnArg>,
    ) -> Result<CallToolResult, McpError> {
        self.run(Call::SetEco { on: a.on }).await
    }

    #[tool(
        description = "Turn Peeper's local detection (people, vehicles, animals) on or off for one camera. Needs control.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn set_detection(
        &self,
        Parameters(a): Parameters<DetectionArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.run(Call::SetDetection {
            camera: a.camera,
            on: a.on,
        })
        .await
    }

    #[tool(
        description = "Move a PTZ camera for a short time, then stop. Pan, tilt and zoom run from -1 to 1. Only cameras with ptz: true. Needs control. The camera really moves.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false
        )
    )]
    async fn ptz_move(
        &self,
        Parameters(a): Parameters<PtzMoveArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.run(Call::PtzMove {
            camera: a.camera,
            pan: a.pan.unwrap_or(0.0),
            tilt: a.tilt.unwrap_or(0.0),
            zoom: a.zoom.unwrap_or(0.0),
            duration_ms: a
                .duration_ms
                .unwrap_or(500)
                .clamp(50, camdeck_mcp_proto::MAX_PTZ_MS),
        })
        .await
    }

    #[tool(
        description = "Move a PTZ camera to one of its saved presets. Only cameras with ptz: true and that preset. Needs control. The camera really moves.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn ptz_goto_preset(
        &self,
        Parameters(a): Parameters<PtzGotoArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.run(Call::PtzGoto {
            camera: a.camera,
            preset: a.preset,
        })
        .await
    }

    #[tool(
        description = "Whether a newer Peeper version is available, being downloaded or installed, and the current version.",
        annotations(read_only_hint = true)
    )]
    async fn update_status(&self) -> Result<CallToolResult, McpError> {
        self.run(Call::UpdateStatus).await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for PeeperMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("peeper-mcp", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

fn code_name(c: ErrorCode) -> &'static str {
    match c {
        ErrorCode::Disabled => "disabled",
        ErrorCode::ControlDisabled => "control_disabled",
        ErrorCode::NotFound => "not_found",
        ErrorCode::Unsupported => "unsupported",
        ErrorCode::Unavailable => "unavailable",
        ErrorCode::Invalid => "invalid",
        ErrorCode::Timeout => "timeout",
        ErrorCode::Internal => "internal",
    }
}

/// Turns Peeper's answer into MCP content: a JSON text block and, for pictures, image blocks.
pub fn render(reply: Reply) -> CallToolResult {
    let json = |v: &serde_json::Value| {
        ContentBlock::text(serde_json::to_string_pretty(v).unwrap_or_default())
    };
    match reply {
        Reply::Image { mime, base64 } => {
            CallToolResult::success(vec![ContentBlock::image(base64, mime)])
        }
        Reply::Alarms { alarms, pictures } => {
            let mut blocks = vec![json(&serde_json::json!({ "alarms": alarms }))];
            for p in pictures {
                blocks.push(ContentBlock::text(format!(
                    "Picture of alarm #{}:",
                    p.index
                )));
                blocks.push(ContentBlock::image(p.base64, p.mime));
            }
            CallToolResult::success(blocks)
        }
        Reply::Cameras { cameras } => {
            CallToolResult::success(vec![json(&serde_json::json!({ "cameras": cameras }))])
        }
        Reply::Status(s) => CallToolResult::success(vec![json(&serde_json::json!(s))]),
        Reply::Update(u) => CallToolResult::success(vec![json(&serde_json::json!(u))]),
        Reply::Eco { on } => CallToolResult::success(vec![json(&serde_json::json!({ "eco": on }))]),
        Reply::Done { message } => CallToolResult::success(vec![ContentBlock::text(message)]),
        Reply::Hello { .. } => CallToolResult::success(vec![ContentBlock::text("ok")]),
    }
}
