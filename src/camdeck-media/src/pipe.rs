//! Named-pipe source (Windows): the core is the pipe server, a bridge helper connects and
//! writes framed access units (bridge protocol 7.3). The record format, the access-unit
//! assembly and the queue gating live in [`crate::pipe_common`]; this module adds the named
//! pipe, its security descriptor and the respawn window.
//!
//! The helper may crash and be respawned by the bridge, so a client EOF without an end record
//! is not the end of the stream: a fresh server instance with the same name waits a short
//! while for the next client. Only after that window passes (or on an end record) does the
//! stream end.

use std::io;
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use camdeck_core::caps::Codec;
use camdeck_core::error::MediaError;
use tokio::net::windows::named_pipe::{NamedPipeServer, PipeMode, ServerOptions};

use crate::demux::{AccessUnit, Tap};
use crate::pipe_common::{Feed, MAX_RECORD, ReadError, Step, Timing, read_record};

/// The only name prefix the core creates pipes under.
const PIPE_PREFIX: &str = r"\\.\pipe\";

/// How often a wait for a client re-checks `Tap::is_closed`.
const CLOSE_POLL: Duration = Duration::from_millis(100);

fn current_user_sid() -> io::Result<String> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut token = HANDLE::default();
    // SAFETY: GetCurrentProcess returns a pseudo handle; `token` is a valid out pointer.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)
            .map_err(|e| io::Error::other(format!("open process token: {e}")))?;
    }
    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            // SAFETY: `self.0` is the token handle OpenProcessToken opened; it is closed only here.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    let _guard = HandleGuard(token);

    let mut len = 0u32;
    // SAFETY: A size query: no buffer, `len` is a valid out pointer.
    unsafe {
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
    }
    if len == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut buf = vec![0u8; len as usize];
    // SAFETY: `buf` is `len` bytes long, as GetTokenInformation asked for.
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            len,
            &mut len,
        )
        .map_err(|e| io::Error::other(format!("get token user: {e}")))?;
    }

    // SAFETY: GetTokenInformation filled `buf` with a TOKEN_USER; `buf` outlives the reference.
    let token_user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    let mut sid_pwstr = windows::core::PWSTR::null();
    // SAFETY: The SID points into `buf`, which is alive; `sid_pwstr` is a valid out pointer.
    unsafe {
        ConvertSidToStringSidW(token_user.User.Sid, &mut sid_pwstr)
            .map_err(|e| io::Error::other(format!("convert sid to string: {e}")))?;
    }
    // SAFETY: ConvertSidToStringSidW returned a NUL-terminated wide string.
    let sid_str = unsafe { sid_pwstr.to_string() }
        .map_err(|e| io::Error::other(format!("decode sid string: {e}")))?;
    // SAFETY: `sid_pwstr` came from ConvertSidToStringSidW and is freed once, here.
    unsafe {
        LocalFree(Some(HLOCAL(sid_pwstr.0 as _)));
    }
    Ok(sid_str)
}

struct PipeSecurity {
    attrs: windows::Win32::Security::SECURITY_ATTRIBUTES,
    sd: windows::Win32::Security::PSECURITY_DESCRIPTOR,
}

impl Drop for PipeSecurity {
    fn drop(&mut self) {
        // SAFETY: `self.sd` came from ConvertStringSecurityDescriptorToSecurityDescriptorW and is freed once.
        unsafe {
            if !self.sd.0.is_null() {
                windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(
                    self.sd.0,
                )));
            }
        }
    }
}

impl PipeSecurity {
    fn for_current_user() -> io::Result<Self> {
        use windows::Win32::Foundation::FALSE;
        use windows::Win32::Security::Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        };
        use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
        use windows::core::PCWSTR;

        let sid = current_user_sid()?;
        let sddl = format!("D:P(A;;GA;;;{sid})");
        let wide: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();

        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: `wide` is NUL-terminated and outlives the call; `sd` is a valid out pointer.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(wide.as_ptr()),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
            .map_err(|e| io::Error::other(format!("convert sddl: {e}")))?;
        }

        let attrs = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: FALSE,
        };

        Ok(Self { attrs, sd })
    }
}

fn new_server(name: &str, first: bool) -> io::Result<NamedPipeServer> {
    let mut sec = PipeSecurity::for_current_user()?;
    // SAFETY: `sec` outlives the call and holds a valid SECURITY_ATTRIBUTES for it.
    unsafe {
        ServerOptions::new()
            .access_inbound(true)
            .access_outbound(false)
            .pipe_mode(PipeMode::Byte)
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(
                name,
                &mut sec.attrs as *mut _ as *mut std::ffi::c_void,
            )
    }
}

enum Wait {
    Connected,
    TimedOut,
    Closed,
    Failed(io::Error),
}

async fn connect_within(server: &NamedPipeServer, within: Duration, tap: &dyn Tap) -> Wait {
    let deadline = Instant::now() + within;
    loop {
        if tap.is_closed() {
            return Wait::Closed;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Wait::TimedOut;
        }
        match tokio::time::timeout(left.min(CLOSE_POLL), server.connect()).await {
            Ok(Ok(())) => return Wait::Connected,
            Ok(Err(e)) => return Wait::Failed(e),
            Err(_) => {}
        }
    }
}

/// Serves the pipe `name` until the stream ends. `start` runs once, with the codec of the
/// first video record, and returns the queue towards the decoder thread.
///
/// `Ok` means the stream ended (end record, no client came back, the decoder hung up or the
/// pipeline was closed); `Err` is a failure to report.
pub(crate) async fn pump(
    name: &str,
    timing: Timing,
    tap: &dyn Tap,
    start: impl FnOnce(Codec) -> Result<SyncSender<AccessUnit>, MediaError>,
) -> Result<(), MediaError> {
    if !name.starts_with(PIPE_PREFIX) {
        tracing::warn!("pipe source name is not under {PIPE_PREFIX}");
        return Err(MediaError::InvalidData);
    }
    let mut server = new_server(name, true)
        .map_err(|e| MediaError::Decoder(format!("pipe: create server: {e}")))?;
    let mut feed = Feed::new(start);
    let mut wait = timing.first_connect;
    let mut first = true;
    loop {
        match connect_within(&server, wait, tap).await {
            Wait::Connected => {}
            Wait::Closed => return Ok(()),
            Wait::TimedOut if first => {
                return Err(MediaError::Decoder(format!(
                    "pipe: no client connected within {} s",
                    wait.as_secs_f32()
                )));
            }
            Wait::TimedOut => {
                tracing::info!("pipe: no client came back; ending the stream");
                return Ok(());
            }
            Wait::Failed(e) => {
                return Err(MediaError::Decoder(format!("pipe: wait for client: {e}")));
            }
        }
        if !first {
            feed.reconnected();
        }
        tracing::debug!(reconnect = !first, "pipe: client connected");
        loop {
            if tap.is_closed() {
                return Ok(());
            }
            let rec = match tokio::time::timeout(timing.stall, read_record(&mut server)).await {
                Ok(r) => r,
                Err(_) => {
                    tracing::warn!("pipe: client went silent; ending the stream");
                    return Ok(());
                }
            };
            match rec {
                Ok(Some(rec)) => {
                    if feed.record(rec, tap)? == Step::Done {
                        return Ok(());
                    }
                }
                // The client is gone without an end record: wait for a respawn.
                Ok(None) | Err(ReadError::Truncated) => break,
                Err(ReadError::Io(e)) => {
                    // A vanished client surfaces as an I/O error as well as an EOF.
                    tracing::debug!("pipe: read ended: {e}");
                    break;
                }
                Err(ReadError::TooShort(len)) => {
                    tracing::warn!("pipe: corrupt record, length {len} is below the header");
                    return Err(MediaError::InvalidData);
                }
                Err(ReadError::Oversize(len)) => {
                    tracing::warn!("pipe: corrupt record, length {len} is above {MAX_RECORD}");
                    return Err(MediaError::InvalidData);
                }
            }
        }
        // The next instance exists before the old one goes away, so the name never vanishes.
        let next = new_server(name, false)
            .map_err(|e| MediaError::Decoder(format!("pipe: create server: {e}")))?;
        server = next;
        wait = timing.reconnect;
        first = false;
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::atomic::AtomicU32;
    use std::sync::atomic::Ordering::Relaxed;
    use std::sync::mpsc::{Receiver, sync_channel};
    use std::sync::{Arc, Mutex};

    use camdeck_core::frame::TileSize;

    use super::*;
    use crate::demux::QUEUE_DEPTH;
    use crate::pipe_common::RECORD_HEADER;
    use crate::pipeline::Shared;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    fn rec(ty: u8, pts: u64, payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&((RECORD_HEADER + payload.len()) as u32).to_le_bytes());
        v.push(ty);
        v.extend_from_slice(&pts.to_le_bytes());
        v.extend_from_slice(payload);
        v
    }

    // 1280x720 High profile SPS and a PPS, from a fixture encode.
    const H264_SPS: &str = "67640c1fac18d00a00b760203c2211a8";
    const H264_PPS: &str = "68ee3c80";
    const H265_VPS: &str = "40010c01ffff016000000300900000030000030096970240";
    const H265_SPS: &str = "420101016000000300900000030000030096a001402005a165974a4211917f430101000003000100000300196005de510000b71b00003d0901";
    const H265_PPS: &str = "4401c1adf03324";

    fn annex_b(nals: &[&str]) -> Vec<u8> {
        let mut v = Vec::new();
        for n in nals {
            v.extend_from_slice(&[0, 0, 0, 1]);
            v.extend_from_slice(&hex(n));
        }
        v
    }

    fn h264_config() -> Vec<u8> {
        annex_b(&[H264_SPS, H264_PPS])
    }

    fn h264_idr() -> Vec<u8> {
        annex_b(&["65888400"])
    }

    fn h264_p(n: u8) -> Vec<u8> {
        annex_b(&[&format!("419a{n:02x}")])
    }

    // ---- named pipe, end to end at the access-unit channel ----

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn unique_name() -> String {
        format!(
            r"\\.\pipe\camdeck-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Relaxed)
        )
    }

    fn fast() -> Timing {
        Timing {
            first_connect: Duration::from_secs(5),
            reconnect: Duration::from_millis(400),
            stall: Duration::from_secs(5),
        }
    }

    /// Opens the pipe write-only like the real helper, retrying while no instance listens.
    fn open_client(name: &str) -> std::fs::File {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match std::fs::OpenOptions::new().write(true).open(name) {
                Ok(f) => return f,
                Err(e) if Instant::now() < deadline => {
                    let _ = e;
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("client could not open {name}: {e}"),
            }
        }
    }

    /// One client session: connect, write every chunk, then close the pipe.
    fn client(name: &str, chunks: Vec<Vec<u8>>) -> std::thread::JoinHandle<()> {
        let name = name.to_owned();
        std::thread::spawn(move || {
            let mut f = open_client(&name);
            for c in chunks {
                f.write_all(&c).unwrap();
            }
        })
    }

    type Starter = Box<dyn FnOnce(Codec) -> Result<SyncSender<AccessUnit>, MediaError>>;

    struct Rig {
        shared: Shared,
        rx: Receiver<AccessUnit>,
        codec: Arc<Mutex<Option<Codec>>>,
        starter: Option<Starter>,
    }

    impl Rig {
        fn new() -> Rig {
            let (tx, rx) = sync_channel(QUEUE_DEPTH);
            let codec = Arc::new(Mutex::new(None));
            let seen = codec.clone();
            Rig {
                shared: Shared::new(None, TileSize { w: 4, h: 2 }),
                rx,
                codec,
                starter: Some(Box::new(move |c| {
                    *seen.lock().unwrap() = Some(c);
                    Ok(tx)
                })),
            }
        }

        async fn run(&mut self, name: &str, timing: Timing) -> Result<(), MediaError> {
            let start = self.starter.take().expect("run once");
            pump(name, timing, &self.shared, start).await
        }

        fn aus(&self) -> Vec<AccessUnit> {
            self.rx.try_iter().collect()
        }
    }

    fn gop(base_pts: u64) -> Vec<Vec<u8>> {
        vec![
            rec(3, base_pts, &h264_config()),
            rec(1, base_pts, &h264_idr()),
            rec(1, base_pts + 40_000, &h264_p(1)),
            rec(4, base_pts + 40_000, &[7; 12]), // audio between the video records
            rec(1, base_pts + 80_000, &h264_p(2)),
        ]
    }

    #[tokio::test]
    async fn delivers_access_units_in_order_with_the_key_flag() {
        let name = unique_name();
        let mut rig = Rig::new();
        let mut chunks = gop(0);
        chunks.push(rec(255, 0, &[]));
        let c = client(&name, chunks);
        rig.run(&name, fast()).await.unwrap();
        c.join().unwrap();

        assert_eq!(*rig.codec.lock().unwrap(), Some(Codec::H264));
        let aus = rig.aus();
        assert_eq!(aus.len(), 3, "audio is skipped");
        assert!(aus[0].is_key && !aus[1].is_key && !aus[2].is_key);
        let mut first = h264_config();
        first.extend(h264_idr());
        assert_eq!(aus[0].data, first, "config merged into the bare IDR");
        assert_eq!(aus[1].data, h264_p(1));
        assert_eq!(aus[2].data, h264_p(2));
        assert_eq!(aus[0].pts_us, Some(0));
        assert_eq!(aus[1].pts_us, Some(40_000));
        assert_eq!(aus[2].pts_us, Some(80_000));
        assert!(aus.iter().all(|a| (a.w, a.h) == (1280, 720)));
    }

    #[tokio::test]
    async fn h265_stream_selects_the_h265_codec() {
        let name = unique_name();
        let mut rig = Rig::new();
        let c = client(
            &name,
            vec![
                rec(3, 0, &annex_b(&[H265_VPS, H265_SPS, H265_PPS])),
                rec(2, 0, &annex_b(&["2601af08"])),
                rec(2, 40_000, &annex_b(&["0201d0"])),
                rec(255, 0, &[]),
            ],
        );
        rig.run(&name, fast()).await.unwrap();
        c.join().unwrap();
        assert_eq!(*rig.codec.lock().unwrap(), Some(Codec::H265));
        let aus = rig.aus();
        assert_eq!(aus.len(), 2);
        assert!(aus[0].is_key && !aus[1].is_key);
        assert_eq!((aus[0].w, aus[0].h), (2560, 1440));
    }

    #[tokio::test]
    async fn a_respawned_client_is_accepted_after_eof() {
        let name = unique_name();
        let mut rig = Rig::new();
        // The first helper dies without an end record; the second starts on a delta frame
        // (skipped), then a keyframe, and finishes cleanly.
        let first = client(&name, gop(0));
        let second_name = name.clone();
        let second = std::thread::spawn(move || {
            first.join().unwrap();
            let mut chunks = vec![rec(1, 0, &h264_p(9))];
            chunks.extend(gop(1_000_000));
            chunks.push(rec(255, 0, &[]));
            client(&second_name, chunks).join().unwrap();
        });
        rig.run(&name, fast()).await.unwrap();
        second.join().unwrap();

        let aus = rig.aus();
        assert_eq!(aus.len(), 6, "3 before and 3 after the respawn");
        assert!(aus[3].is_key, "the stray delta frame did not come through");
        assert_eq!(aus[4].data, h264_p(1));
        assert_eq!(rig.shared.skips(), 1);
    }

    #[tokio::test]
    async fn no_client_after_eof_ends_the_stream() {
        let name = unique_name();
        let mut rig = Rig::new();
        let c = client(&name, gop(0));
        let t = Instant::now();
        rig.run(&name, fast()).await.unwrap();
        c.join().unwrap();
        assert!(t.elapsed() < Duration::from_secs(4), "{:?}", t.elapsed());
        assert_eq!(rig.aus().len(), 3);
    }

    #[tokio::test]
    async fn no_first_client_is_a_connect_error() {
        let mut rig = Rig::new();
        let timing = Timing {
            first_connect: Duration::from_millis(250),
            ..fast()
        };
        let err = rig.run(&unique_name(), timing).await.unwrap_err();
        assert!(
            matches!(&err, MediaError::Decoder(m) if m.contains("no client")),
            "{err:?}"
        );
        assert!(
            rig.codec.lock().unwrap().is_none(),
            "no decoder was started"
        );
    }

    #[tokio::test]
    async fn closing_stops_a_waiting_pump_promptly() {
        let name = unique_name();
        let mut rig = Rig::new();
        let timing = Timing {
            first_connect: Duration::from_secs(60),
            ..fast()
        };
        rig.shared.closed.store(true, Relaxed);
        let t = Instant::now();
        rig.run(&name, timing).await.unwrap();
        assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
    }

    #[tokio::test]
    async fn closing_stops_a_pump_between_records() {
        let name = unique_name();
        let mut rig = Rig::new();
        let shared_closed = &rig.shared.closed;
        let c = client(&name, gop(0));
        // Close after the first records went through; the client has already hung up, so the
        // pump would otherwise wait the reconnect window.
        let started = Instant::now();
        let timing = Timing {
            reconnect: Duration::from_secs(60),
            ..fast()
        };
        let run = {
            let start = rig.starter.take().unwrap();
            pump(&name, timing, &rig.shared, start)
        };
        let closer = async {
            tokio::time::sleep(Duration::from_millis(600)).await;
            shared_closed.store(true, Relaxed);
        };
        let (res, ()) = tokio::join!(run, closer);
        res.unwrap();
        c.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn an_oversize_record_fails_the_stream() {
        let name = unique_name();
        let mut rig = Rig::new();
        let c = client(
            &name,
            vec![((MAX_RECORD + 1) as u32).to_le_bytes().to_vec()],
        );
        let err = rig.run(&name, fast()).await.unwrap_err();
        c.join().unwrap();
        assert_eq!(err, MediaError::InvalidData);
    }

    #[tokio::test]
    async fn a_pipe_outside_the_pipe_namespace_is_refused() {
        let mut rig = Rig::new();
        let err = rig.run(r"C:\temp\nope", fast()).await.unwrap_err();
        assert_eq!(err, MediaError::InvalidData);
    }

    #[tokio::test]
    async fn a_second_server_with_the_same_name_cannot_be_created() {
        let name = unique_name();
        let _held = new_server(&name, true).unwrap();
        assert!(
            new_server(&name, true).is_err(),
            "first_pipe_instance(true)"
        );
    }

    /// True when `sddl` names `sid`, either literally or by the alias Windows
    /// prints for a well-known account (the built-in Administrator, RID 500,
    /// prints as `LA`; CI runners run as that account).
    fn sddl_names_sid(sddl: &str, sid: &str) -> bool {
        if sddl.contains(&format!(";;;{sid})")) {
            return true;
        }
        let is_machine_account = sid.starts_with("S-1-5-21-");
        is_machine_account && sid.ends_with("-500") && sddl.contains(";;;LA)")
    }

    #[test]
    fn sddl_sid_match_accepts_the_builtin_admin_alias_only_for_rid_500() {
        let admin = "S-1-5-21-1-2-3-500";
        let user = "S-1-5-21-1-2-3-1001";
        assert!(sddl_names_sid("D:P(A;;FA;;;LA)", admin));
        assert!(sddl_names_sid(&format!("D:P(A;;FA;;;{user})"), user));
        assert!(!sddl_names_sid("D:P(A;;FA;;;LA)", user));
        assert!(!sddl_names_sid("D:P(A;;FA;;;S-1-5-21-1-2-3-10010)", user));
    }

    #[tokio::test]
    async fn pipe_security_descriptor_allows_only_current_user() {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree};
        use windows::Win32::Security::Authorization::{
            ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
            SE_KERNEL_OBJECT,
        };
        use windows::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};

        let name = unique_name();
        let server = new_server(&name, true).unwrap();
        let handle = HANDLE(server.as_raw_handle() as _);

        let mut p_sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: `handle` is the live pipe handle; `p_sd` is a valid out pointer.
        let ret = unsafe {
            GetSecurityInfo(
                handle,
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                None,
                None,
                Some(&mut p_sd),
            )
        };
        assert!(ret.is_ok(), "GetSecurityInfo failed: {ret:?}");

        let mut sddl_pwstr = windows::core::PWSTR::null();
        // SAFETY: `p_sd` came from GetSecurityInfo; `sddl_pwstr` is a valid out pointer.
        unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                p_sd,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &mut sddl_pwstr,
                None,
            )
            .unwrap();
        }
        // SAFETY: The conversion above returned a NUL-terminated wide string.
        let sddl = unsafe { sddl_pwstr.to_string().unwrap() };
        // SAFETY: Both buffers were allocated by the calls above and are freed once, here.
        unsafe {
            LocalFree(Some(HLOCAL(sddl_pwstr.0 as _)));
            LocalFree(Some(HLOCAL(p_sd.0)));
        }

        let user_sid = current_user_sid().unwrap();
        assert!(
            sddl_names_sid(&sddl, &user_sid),
            "SDDL must contain current user SID: {sddl}"
        );
        assert!(
            sddl.contains("D:P(A;;FA;;;") || sddl.contains("D:P(A;;GA;;;"),
            "SDDL must be a protected DACL with full access: {sddl}"
        );
        assert!(
            !sddl.contains(";;;WD)"),
            "SDDL must not grant access to Everyone (WD): {sddl}"
        );
        assert!(
            !sddl.contains(";;;AU)"),
            "SDDL must not grant access to Authenticated Users (AU): {sddl}"
        );
    }
}
