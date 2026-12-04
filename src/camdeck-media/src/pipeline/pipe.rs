//! Named-pipe source: the core is the pipe server, a bridge helper connects and writes
//! framed access units (bridge protocol 7.3).
//!
//! Records are `[u32 len LE][u8 type][u64 pts_us LE][payload]` where `len` counts the type,
//! the timestamp and the payload. Video records carry one Annex B access unit and become the
//! same [`AccessUnit`] the RTSP demux produces, so the decoder thread, the keyframe gate and
//! the queue-full dropping are shared. Codec config records carry parameter sets; they are
//! put in front of a keyframe that arrives without its own. Audio records (AAC in ADTS,
//! G.711 µ-law and A-law) go to the tile's audio tap and the recorder (ADR-0015).
//!
//! The helper may crash and be respawned by the bridge, so a client EOF without an end record
//! is not the end of the stream: a fresh server instance with the same name waits a short
//! while for the next client. Only after that window passes (or on an end record) does the
//! stream end.

use std::io;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{SyncSender, TrySendError};
use std::time::{Duration, Instant};

use camdeck_core::caps::Codec;
use camdeck_core::error::MediaError;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::net::windows::named_pipe::{NamedPipeServer, PipeMode, ServerOptions};

use super::Shared;
use super::demux::{AccessUnit, IdrGate, nal_units};
use crate::audio::{AudioCodec, AudioPacket};

/// The largest `len` a record may announce. A bigger value is a corrupt stream.
pub(crate) const MAX_RECORD: usize = 8 * 1024 * 1024;

/// Type (1) + timestamp (8).
const RECORD_HEADER: usize = 9;

const T_H264: u8 = 1;
const T_H265: u8 = 2;
const T_CONFIG: u8 = 3;
const T_AAC: u8 = 4;
const T_MULAW: u8 = 5;
const T_ALAW: u8 = 6;
const T_END: u8 = 255;

/// The only name prefix the core creates pipes under.
const PIPE_PREFIX: &str = r"\\.\pipe\";

/// How often a wait for a client re-checks `Shared::is_closed`.
const CLOSE_POLL: Duration = Duration::from_millis(100);

/// How long each phase waits.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timing {
    /// For the first client.
    pub first_connect: Duration,
    /// For a respawned client after an EOF without an end record.
    pub reconnect: Duration,
    /// A connected client that sends nothing for this long is treated as gone for good.
    pub stall: Duration,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            first_connect: Duration::from_secs(15),
            reconnect: Duration::from_secs(10),
            stall: Duration::from_secs(30),
        }
    }
}

/// One parsed record.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Record {
    Video {
        codec: Codec,
        pts_us: u64,
        data: Vec<u8>,
    },
    Config(Vec<u8>),
    Audio(AudioPacket),
    /// Record types this version does not know.
    Skipped,
    End,
}

#[derive(Debug)]
pub(crate) enum ReadError {
    /// The stream ended inside a record.
    Truncated,
    /// `len` is smaller than the type and timestamp.
    TooShort(usize),
    /// `len` is above [`MAX_RECORD`].
    Oversize(usize),
    Io(io::Error),
}

/// The next record; `None` is a clean EOF on a record boundary.
pub(crate) async fn read_record<R: AsyncRead + Unpin>(
    r: &mut R,
) -> Result<Option<Record>, ReadError> {
    let mut len = [0u8; 4];
    let mut got = 0;
    while got < len.len() {
        let n = r.read(&mut len[got..]).await.map_err(ReadError::Io)?;
        if n == 0 {
            return if got == 0 {
                Ok(None)
            } else {
                Err(ReadError::Truncated)
            };
        }
        got += n;
    }
    let len = u32::from_le_bytes(len) as usize;
    if len < RECORD_HEADER {
        return Err(ReadError::TooShort(len));
    }
    if len > MAX_RECORD {
        return Err(ReadError::Oversize(len));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).await.map_err(|e| {
        if e.kind() == io::ErrorKind::UnexpectedEof {
            ReadError::Truncated
        } else {
            ReadError::Io(e)
        }
    })?;
    let ty = body[0];
    let mut pts = [0u8; 8];
    pts.copy_from_slice(&body[1..RECORD_HEADER]);
    let pts_us = u64::from_le_bytes(pts);
    body.drain(..RECORD_HEADER);
    Ok(Some(match ty {
        T_H264 => Record::Video {
            codec: Codec::H264,
            pts_us,
            data: body,
        },
        T_H265 => Record::Video {
            codec: Codec::H265,
            pts_us,
            data: body,
        },
        T_CONFIG => Record::Config(body),
        T_AAC | T_MULAW | T_ALAW => Record::Audio(AudioPacket {
            codec: match ty {
                T_AAC => AudioCodec::Aac,
                T_MULAW => AudioCodec::Mulaw,
                _ => AudioCodec::Alaw,
            },
            data: body,
            pts_us: i64::try_from(pts_us).ok(),
        }),
        T_END => Record::End,
        _ => Record::Skipped,
    }))
}

/// Turns video records into [`AccessUnit`]s and keeps the last codec config.
#[derive(Default)]
pub(crate) struct Assembler {
    codec: Option<Codec>,
    /// Annex B parameter sets from the last config record.
    config: Vec<u8>,
    /// Picture size of the current parameter sets, `0` when unknown.
    w: u32,
    h: u32,
}

impl Assembler {
    pub fn config(&mut self, data: Vec<u8>) {
        // Only an Annex B buffer with at least one NAL unit is usable.
        if nal_units(&data).next().is_some() {
            self.config = data;
            self.w = 0;
            self.h = 0;
        }
    }

    pub fn video(
        &mut self,
        codec: Codec,
        pts_us: u64,
        data: Vec<u8>,
    ) -> Result<AccessUnit, MediaError> {
        match self.codec {
            None => self.codec = Some(codec),
            Some(c) if c != codec => {
                return Err(MediaError::Decoder("pipe: codec changed mid-stream".into()));
            }
            Some(_) => {}
        }
        let (is_key, has_sps) = scan(codec, &data);
        let dims = if has_sps {
            sps_dims(codec, &data)
        } else if self.w == 0 {
            sps_dims(codec, &self.config)
        } else {
            None
        };
        if let Some((w, h)) = dims {
            (self.w, self.h) = (w, h);
        }
        let data = if is_key && !has_sps && !self.config.is_empty() {
            let mut merged = Vec::with_capacity(self.config.len() + data.len());
            merged.extend_from_slice(&self.config);
            merged.extend_from_slice(&data);
            merged
        } else {
            data
        };
        Ok(AccessUnit {
            data,
            is_key,
            w: self.w,
            h: self.h,
            pts_us: i64::try_from(pts_us).ok(),
        })
    }
}

/// `(has a random access point NAL, has an SPS)` of an Annex B buffer.
fn scan(codec: Codec, data: &[u8]) -> (bool, bool) {
    let (mut key, mut sps) = (false, false);
    for nal in nal_units(data) {
        match codec {
            Codec::H264 => match nal[0] & 0x1F {
                5 => key = true,
                7 => sps = true,
                _ => {}
            },
            Codec::H265 => match (nal[0] >> 1) & 0x3F {
                16..=21 => key = true,
                33 => sps = true,
                _ => {}
            },
        }
    }
    (key, sps)
}

/// Picture size from the first SPS in an Annex B buffer.
pub(crate) fn sps_dims(codec: Codec, data: &[u8]) -> Option<(u32, u32)> {
    nal_units(data).find_map(|nal| match codec {
        Codec::H264 if nal[0] & 0x1F == 7 => h264_sps_dims(nal),
        Codec::H265 if (nal[0] >> 1) & 0x3F == 33 => h265_sps_dims(nal),
        _ => None,
    })
}

/// MSB-first bit reader over an RBSP.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<u32> {
        let byte = *self.data.get(self.pos / 8)?;
        let bit = (byte >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Some(u32::from(bit))
    }

    fn u(&mut self, n: u32) -> Option<u32> {
        let mut v = 0u64;
        for _ in 0..n {
            v = v << 1 | u64::from(self.bit()?);
        }
        u32::try_from(v).ok()
    }

    fn skip(&mut self, n: usize) -> Option<()> {
        self.pos += n;
        (self.pos <= self.data.len() * 8).then_some(())
    }

    /// Unsigned Exp-Golomb.
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        let rest = self.u(zeros)?;
        u32::try_from((1u64 << zeros) - 1 + u64::from(rest)).ok()
    }

    /// Signed Exp-Golomb.
    fn se(&mut self) -> Option<i32> {
        let k = i64::from(self.ue()?);
        let v = if k % 2 == 1 { (k + 1) / 2 } else { -(k / 2) };
        i32::try_from(v).ok()
    }
}

/// Drops the emulation prevention bytes (`00 00 03`) of a NAL payload.
fn unescape(nal: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nal.len());
    let mut zeros = 0;
    for &b in nal {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

/// Plausible picture sizes only; a bad parse must not reach the decoder as a huge texture.
fn plausible(w: u64, h: u64) -> Option<(u32, u32)> {
    ((1..=16384).contains(&w) && (1..=16384).contains(&h)).then_some((w as u32, h as u32))
}

/// `(SubWidthC, SubHeightC)` for a chroma array type.
fn chroma_units(chroma_array_type: u32) -> (u64, u64) {
    match chroma_array_type {
        1 => (2, 2),
        2 => (2, 1),
        _ => (1, 1),
    }
}

fn skip_scaling_list(b: &mut Bits<'_>, size: usize) -> Option<()> {
    let (mut last, mut next) = (8i32, 8i32);
    for _ in 0..size {
        if next != 0 {
            next = (last + b.se()? + 256).rem_euclid(256);
        }
        if next != 0 {
            last = next;
        }
    }
    Some(())
}

/// Coded size minus the cropping window, from an H.264 SPS NAL unit (header byte included).
fn h264_sps_dims(nal: &[u8]) -> Option<(u32, u32)> {
    let rbsp = unescape(nal.get(1..)?);
    let mut b = Bits {
        data: &rbsp,
        pos: 0,
    };
    let profile = b.u(8)?;
    b.skip(16)?; // constraint flags, level_idc
    b.ue()?; // seq_parameter_set_id
    let (mut chroma, mut separate) = (1, false);
    if [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135].contains(&profile) {
        chroma = b.ue()?;
        if chroma == 3 {
            separate = b.bit()? == 1;
        }
        b.ue()?; // bit_depth_luma_minus8
        b.ue()?; // bit_depth_chroma_minus8
        b.bit()?; // qpprime_y_zero_transform_bypass_flag
        if b.bit()? == 1 {
            for i in 0..if chroma == 3 { 12 } else { 8 } {
                if b.bit()? == 1 {
                    skip_scaling_list(&mut b, if i < 6 { 16 } else { 64 })?;
                }
            }
        }
    }
    b.ue()?; // log2_max_frame_num_minus4
    match b.ue()? {
        0 => {
            b.ue()?; // log2_max_pic_order_cnt_lsb_minus4
        }
        1 => {
            b.bit()?;
            b.se()?;
            b.se()?;
            for _ in 0..b.ue()?.min(255) {
                b.se()?;
            }
        }
        _ => {}
    }
    b.ue()?; // max_num_ref_frames
    b.bit()?; // gaps_in_frame_num_value_allowed_flag
    let width_mbs = u64::from(b.ue()?) + 1;
    let height_map_units = u64::from(b.ue()?) + 1;
    let frame_mbs_only = u64::from(b.bit()?);
    if frame_mbs_only == 0 {
        b.bit()?; // mb_adaptive_frame_field_flag
    }
    b.bit()?; // direct_8x8_inference_flag
    let mut crop = [0u64; 4]; // left, right, top, bottom
    if b.bit()? == 1 {
        for c in &mut crop {
            *c = u64::from(b.ue()?);
        }
    }
    let (sub_w, sub_h) = chroma_units(if separate { 0 } else { chroma });
    let unit_y = sub_h * (2 - frame_mbs_only);
    let w = (width_mbs * 16).checked_sub(sub_w * (crop[0] + crop[1]))?;
    let h =
        (height_map_units * 16 * (2 - frame_mbs_only)).checked_sub(unit_y * (crop[2] + crop[3]))?;
    plausible(w, h)
}

/// Coded size minus the conformance window, from an H.265 SPS NAL unit (2-byte header).
fn h265_sps_dims(nal: &[u8]) -> Option<(u32, u32)> {
    let rbsp = unescape(nal.get(2..)?);
    let mut b = Bits {
        data: &rbsp,
        pos: 0,
    };
    b.skip(4)?; // sps_video_parameter_set_id
    let max_sub_layers_minus1 = b.u(3)? as usize;
    b.skip(1)?; // sps_temporal_id_nesting_flag
    b.skip(96)?; // general profile_tier_level
    let mut sub = [(false, false); 8];
    for s in sub.iter_mut().take(max_sub_layers_minus1) {
        *s = (b.bit()? == 1, b.bit()? == 1);
    }
    if max_sub_layers_minus1 > 0 {
        b.skip(2 * (8 - max_sub_layers_minus1))?;
    }
    for &(profile_present, level_present) in sub.iter().take(max_sub_layers_minus1) {
        if profile_present {
            b.skip(88)?;
        }
        if level_present {
            b.skip(8)?;
        }
    }
    b.ue()?; // sps_seq_parameter_set_id
    let chroma = b.ue()?;
    let separate = chroma == 3 && b.bit()? == 1;
    let width = u64::from(b.ue()?);
    let height = u64::from(b.ue()?);
    let mut crop = [0u64; 4];
    if b.bit()? == 1 {
        for c in &mut crop {
            *c = u64::from(b.ue()?);
        }
    }
    let (sub_w, sub_h) = chroma_units(if separate { 0 } else { chroma });
    let w = width.checked_sub(sub_w * (crop[0] + crop[1]))?;
    let h = height.checked_sub(sub_h * (crop[2] + crop[3]))?;
    plausible(w, h)
}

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

async fn connect_within(server: &NamedPipeServer, within: Duration, shared: &Shared) -> Wait {
    let deadline = Instant::now() + within;
    loop {
        if shared.is_closed() {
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
    shared: &Shared,
    start: impl FnOnce(Codec) -> Result<SyncSender<AccessUnit>, MediaError>,
) -> Result<(), MediaError> {
    if !name.starts_with(PIPE_PREFIX) {
        tracing::warn!("pipe source name is not under {PIPE_PREFIX}");
        return Err(MediaError::InvalidData);
    }
    let mut server = new_server(name, true)
        .map_err(|e| MediaError::Decoder(format!("pipe: create server: {e}")))?;
    let mut start = Some(start);
    let mut sender: Option<SyncSender<AccessUnit>> = None;
    let mut asm = Assembler::default();
    let mut gate = IdrGate::default();
    let mut wait = timing.first_connect;
    let mut first = true;
    loop {
        match connect_within(&server, wait, shared).await {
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
            // A respawned helper restarts the stream; whatever it sends before its first
            // keyframe cannot be decoded against the old references.
            gate.on_queue_full();
        }
        tracing::debug!(reconnect = !first, "pipe: client connected");
        loop {
            if shared.is_closed() {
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
                Ok(Some(Record::End)) => return Ok(()),
                Ok(Some(Record::Skipped)) => {}
                Ok(Some(Record::Config(data))) => asm.config(data),
                Ok(Some(Record::Audio(pkt))) => shared.tap_audio(pkt),
                Ok(Some(Record::Video {
                    codec,
                    pts_us,
                    data,
                })) => {
                    if sender.is_none()
                        && let Some(f) = start.take()
                    {
                        sender = Some(f(codec)?);
                    }
                    let Some(tx) = sender.as_ref() else {
                        return Ok(());
                    };
                    let au = asm.video(codec, pts_us, data)?;
                    shared.tap(codec, &au);
                    if !gate.admit(au.is_key) {
                        shared.skips.fetch_add(1, Relaxed);
                        continue;
                    }
                    match tx.try_send(au) {
                        Ok(()) => {}
                        Err(TrySendError::Full(_)) => {
                            gate.on_queue_full();
                            shared.dropped.fetch_add(1, Relaxed);
                        }
                        Err(TrySendError::Disconnected(_)) => return Ok(()),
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
    use std::sync::mpsc::{Receiver, sync_channel};
    use std::sync::{Arc, Mutex};

    use camdeck_core::frame::TileSize;

    use super::*;
    use crate::pipeline::demux::QUEUE_DEPTH;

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

    // ---- record parser ----

    async fn parse(bytes: &[u8]) -> Result<Option<Record>, ReadError> {
        let mut r = bytes;
        read_record(&mut r).await
    }

    #[tokio::test]
    async fn parses_a_video_record() {
        let au = h264_idr();
        let got = parse(&rec(1, 42, &au)).await.unwrap().unwrap();
        assert_eq!(
            got,
            Record::Video {
                codec: Codec::H264,
                pts_us: 42,
                data: au
            }
        );
    }

    #[tokio::test]
    async fn parses_h265_config_audio_and_end() {
        let au = annex_b(&["2601af"]);
        assert_eq!(
            parse(&rec(2, 0, &au)).await.unwrap().unwrap(),
            Record::Video {
                codec: Codec::H265,
                pts_us: 0,
                data: au
            }
        );
        assert_eq!(
            parse(&rec(3, 0, &[1, 2])).await.unwrap().unwrap(),
            Record::Config(vec![1, 2])
        );
        for (ty, codec) in [
            (4, AudioCodec::Aac),
            (5, AudioCodec::Mulaw),
            (6, AudioCodec::Alaw),
        ] {
            assert_eq!(
                parse(&rec(ty, 41_000, &[9; 5])).await.unwrap().unwrap(),
                Record::Audio(AudioPacket {
                    codec,
                    data: vec![9; 5],
                    pts_us: Some(41_000),
                })
            );
        }
        assert_eq!(
            parse(&rec(77, 0, &[9; 5])).await.unwrap().unwrap(),
            Record::Skipped
        );
        assert_eq!(
            parse(&rec(255, 0, &[])).await.unwrap().unwrap(),
            Record::End
        );
    }

    #[tokio::test]
    async fn reads_consecutive_records_then_clean_eof() {
        let mut bytes = rec(3, 0, &[1]);
        bytes.extend(rec(255, 1, &[]));
        let mut r = &bytes[..];
        assert_eq!(
            read_record(&mut r).await.unwrap().unwrap(),
            Record::Config(vec![1])
        );
        assert_eq!(read_record(&mut r).await.unwrap().unwrap(), Record::End);
        assert!(read_record(&mut r).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn truncated_records_are_reported() {
        let full = rec(1, 0, &h264_idr());
        // Inside the length prefix, inside the header, inside the payload.
        for cut in [2, 6, full.len() - 1] {
            assert!(
                matches!(parse(&full[..cut]).await, Err(ReadError::Truncated)),
                "cut at {cut}"
            );
        }
    }

    #[tokio::test]
    async fn oversize_and_too_short_lengths_are_rejected() {
        let over = ((MAX_RECORD + 1) as u32).to_le_bytes();
        assert!(matches!(parse(&over).await, Err(ReadError::Oversize(_))));
        let max = (MAX_RECORD as u32).to_le_bytes();
        // Exactly the limit is accepted by the length check (the body is then truncated).
        assert!(matches!(parse(&max).await, Err(ReadError::Truncated)));
        let short = 8u32.to_le_bytes();
        assert!(matches!(parse(&short).await, Err(ReadError::TooShort(8))));
    }

    // ---- assembler and SPS ----

    #[test]
    fn config_is_prepended_to_a_bare_keyframe() {
        let mut a = Assembler::default();
        a.config(h264_config());
        let au = a.video(Codec::H264, 1_000, h264_idr()).unwrap();
        assert!(au.is_key);
        assert_eq!((au.w, au.h), (1280, 720));
        assert_eq!(au.pts_us, Some(1_000));
        let mut want = h264_config();
        want.extend(h264_idr());
        assert_eq!(au.data, want);
        // A delta frame is passed through untouched.
        let p = a.video(Codec::H264, 41_000, h264_p(1)).unwrap();
        assert!(!p.is_key);
        assert_eq!(p.data, h264_p(1));
        assert_eq!((p.w, p.h), (1280, 720));
        assert_eq!(p.pts_us, Some(41_000));
    }

    #[test]
    fn keyframe_with_its_own_sps_is_not_merged() {
        let mut a = Assembler::default();
        a.config(annex_b(&["6742c01e", "68ce"]));
        let mut own = h264_config();
        own.extend(h264_idr());
        let au = a.video(Codec::H264, 0, own.clone()).unwrap();
        assert_eq!(au.data, own);
        assert_eq!((au.w, au.h), (1280, 720));
    }

    #[test]
    fn keyframe_without_any_config_is_passed_on() {
        let mut a = Assembler::default();
        let au = a.video(Codec::H264, 0, h264_idr()).unwrap();
        assert!(au.is_key);
        assert_eq!((au.w, au.h), (0, 0));
        assert_eq!(au.data, h264_idr());
    }

    #[test]
    fn h265_keyframe_merges_config_and_reads_dimensions() {
        let mut a = Assembler::default();
        a.config(annex_b(&[H265_VPS, H265_SPS, H265_PPS]));
        let idr = annex_b(&["2601af08"]); // IDR_W_RADL
        let au = a.video(Codec::H265, 0, idr.clone()).unwrap();
        assert!(au.is_key);
        assert_eq!((au.w, au.h), (2560, 1440));
        assert!(au.data.len() > idr.len());
        assert!(au.data.ends_with(&idr));
        let trail = a.video(Codec::H265, 40_000, annex_b(&["0201d0"])).unwrap(); // TRAIL_R
        assert!(!trail.is_key);
    }

    #[test]
    fn a_codec_change_is_an_error() {
        let mut a = Assembler::default();
        a.video(Codec::H264, 0, h264_idr()).unwrap();
        assert!(a.video(Codec::H265, 40_000, annex_b(&["2601af"])).is_err());
    }

    #[test]
    fn sps_dimensions() {
        assert_eq!(
            sps_dims(Codec::H264, &annex_b(&[H264_SPS])),
            Some((1280, 720))
        );
        assert_eq!(
            sps_dims(Codec::H265, &annex_b(&[H265_VPS, H265_SPS])),
            Some((2560, 1440))
        );
        // Garbage and truncated SPS give nothing rather than a wrong size.
        assert_eq!(sps_dims(Codec::H264, &annex_b(&["67640c"])), None);
        assert_eq!(sps_dims(Codec::H265, &annex_b(&["420101"])), None);
        assert_eq!(sps_dims(Codec::H264, &annex_b(&["65888400"])), None);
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
