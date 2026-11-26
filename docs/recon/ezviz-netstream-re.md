# EZVIZ NetStream / libCASClient reverse engineering (spike S3)

Date: 2026-11-24. Branch: `s3-netstream-re`. Follows `docs/spikes/s2-netstream.md`.
Goal: remote live view and SD-card playback through Studio's installed 32-bit libraries,
driven from our own helper process, so that only the owner's login is missing for a real
live stream.

Status keys: **CONFIRMED** = direct evidence (decompiled address, live run, or cited
source); **GUESS** = inferred, needs a live run.

## Method and guard rails

- Static analysis: Ghidra 12.2 headless (`spikes/s3/ghidra/headless.cmd`, `DumpAll.java`)
  over `libCASClient.dll`, `NetStream.dll`, `SystemTransform.dll` and `PlayCtrl.dll`, loaded
  read-only from the Studio folder. Output (exports, imports, strings, full decompilation) is
  scratch under `$CARGO_TARGET_DIR\tmp\re` and is not committed (vendor code).
- Ghidra state is redirected to `E:\Applications\Ghidra\home` (APPDATA, LOCALAPPDATA, TEMP),
  so nothing lands on C:. The Studio folder snapshot before and after the analysis was
  identical.
- Dynamic analysis only in our own helper (`helpers/ezviz-cas`), relaunched at low integrity
  (S-1-16-4096), with the DLL search path limited to system dirs + `hplugin\netstream` + the
  Studio root. Every run goes through `spikes/s3/run.sh`, which diffs a full snapshot of the
  Studio folder and stops on any change.
- Never bound: `PtzCtrl`, `PtzPresetCtrl`, `FormatDisk`, `DevUpgrade`, `DevDefence`,
  `DisplayCtrl` (`cas::FORBIDDEN`, unit-tested).

## libCASClient vs NetStream: which one to drive

NetStream exposes a VC90 C++ plugin interface (`hpr_string` arguments, 17 undocumented
methods) and makes its own cloud calls with an embedded app secret; it also reads and writes
config XML next to its module. libCASClient is a flat C API (stdcall, structs by value) that
NetStream itself calls by name through `GetProcAddress`. Driving libCASClient directly costs
struct-layout recovery but no C++ ABI emulation, and leaves the cloud calls in our own code,
where secrets are under our control. **Decision: drive libCASClient; use NetStream only as a
reference for how it fills the structs.**

## Live results

| Run | Result |
|---|---|
| `run.sh selftest selftest` (Rust helper, low IL) | integrity 0x1000, `GetVersion` = `v2.18.7.202601103`, `InitLib` = 0, `FiniLib` = 0; the lib also prints `SRT VERSION: 1.2.6.230417` and `libecdhcryption=v1.3.5.20260526`. Studio folder unchanged. |

## Open-source prior art

- **pyEzvizApi** (RenierM26, Apache-2.0, <https://github.com/RenierM26/pyEzvizApi>) does not
  use libCASClient; it reimplements the cloud API, a CAS client (`cloud/cas.py`) and the
  stream decryption (`streaming/media/crypto.py`, `mpegps.py`). Reported by our research
  pass; details are verified against the decompiled code below before use.

## libCASClient call surface

| Call | Signature | Status |
|---|---|---|
| `CASClient_InitLib` / `FiniLib` | `int __cdecl (void)` | CONFIRMED live |
| `_CASClient_GetVersion@0` | `const char* __stdcall (void)` | CONFIRMED live |
| `CASClient_CreateSession` (`10035c50`) | `int __stdcall (u32 a, u32 b, u32 c)` → session handle 0..255 or -1; forwards to `FUN_1007ef80(obj,a,b,c,2)` | CONFIRMED arity; meaning of a/b/c pending |
| `CASClient_CreateSessionEx` (`10035d40`) | as above plus a 16-bit 4th argument replacing the constant 2 | CONFIRMED arity |
| `CASClient_Start` (`1003f1b0`) | `int __stdcall (u32 session, START_INFO info /*1456 B by value*/, u32 iStreamMethod /*0..5*/)` | CONFIRMED (0x16c-dword copy, `iStreamMethod < 6` check) |
| `CASClient_StartP2PPlay` (`1003f2f0`) | `int __stdcall (u32 session, P2P_INFO* info)`; `info` starts with the device serial string, int at +0x80 must be ≥ 0 (channel) | CONFIRMED partial |

NetStream binds 74 libCASClient symbols by name (`FUN_100c1b70`) into a table at
`DAT_10167348` (slot +0x0c = `CASClient_Start`, +0xf4 = `StartP2PPlay`, +0x48 =
`CloudPlayStart`). `InviteRealStreamStart/Stop` and `GetDevPermanentKey` are exported but
not in that table, so Studio does not use them: live view goes through `CASClient_Start`.

`START_INFO` fields known so far (from `FUN_100814f0`): +0x08 device serial (passed to the
transport as `dev`), +0xD0 an int passed with it, +0x264/+0x268 transport settings,
+0x26C flag, +0x494 `CheckInterval` (clamped 180..1800 s). `iStreamMethod` 1 and 2 select
two transports (2 makes the device "guess type", i.e. NAT traversal).

<!-- Sections below are filled in as the RE strands land. -->

## Cloud token flow and CAS protocol

Sources: decompiled NetStream/libCASClient (addresses below) and pyEzvizApi (Apache-2.0).
No token, key or account value appears in this document or in the repo.

**Who logs in.** Account login (user/password, MFA verification code) happens in Studio's
CEF layer, not in NetStream or libCASClient. NetStream receives the account session
(`clientSession`, used as `ssid` and as CAS `<ClientID>`) and device descriptors from that
layer. Our helper therefore performs the login itself with the REST flow documented by
pyEzvizApi (see `ezviz-protocols.md` §8).

| Step | Call | Evidence |
|---|---|---|
| Relay token | `GET <tokenUrl>vtdutoken?ssid=&sn=&cno=` (+ `&key=<sn>_<cno>_<code>`) → JSON `retcode`, `token` | CONFIRMED NetStream `FUN_1007d760`, `FUN_1007e420` |
| Token pool | `GET <tokenUrl>vtdutoken2?ssid=&sign=<HDSign>` → JSON `retcode`, `tokens[]` | CONFIRMED NetStream `FUN_100abb10` |
| HDSign | lowercase hex MD5 of `"%s|%s"` over two host hardware identifiers | CONFIRMED `FUN_100854d0`; input order GUESS |
| Stream servers | `/v3/streaming/vtm/{serial}/{channel}` (VTM/CAS/STUN addresses) | CONFIRMED pyEzvizApi; Studio does this in the CEF layer |

**CAS framing** (TLS): 32-byte header — magic `0x9EBAACE9`, version `0x01000000`, sequence,
reserved, command, flags, body length, size hint — then an XML body
`<Request><ClientID>…</ClientID>…</Request>` (`FUN_1000cbb0`) and a 32-hex-char trailer.

| Cmd | Name | Response fields used |
|---|---|---|
| `0x2001` | GetDevOperationCode | `OperationCode`, `Key`, `Algorithm="AES128"` (`FUN_10015d10`) |
| `0x2845` | GetDevPermanentKey | permanent key (`FUN_10017200`) |
| `0x3101` / `0x3103` | InviteRealtimeStream / Bye | `StreamHeader Base64Data` (= 40-byte IMKH header), `OperationCode`, `Key` (`FUN_10018e10`) |
| `0x3201` / `0x3203` | SearchRecordByMounth / SearchRecordFile | record list; times `%04d%02d%02dT%02d%02d%02dZ` |
| `0x2009`, `0x200b`–`0x2017` | PlaybackStart, Continue, Pause, Resume, Seek (`0x2011`), ChangeRate | — |

Never sent by the helper: `0x2883` FormatDisk, `0x300f` DevDefence, `0x3013` DevUpgrade,
`0x3331` PtzCtrl, `0x3460` PtzPresetCtrl, `0x3466` DisplayCtrl, `0x3441` SetGlintLight,
`0x4909`/`0x491d` PTZ positioning, `0x490b`/`0x4913`/`0x4921`/`0x495b` device settings.

**Connection order** (NetStream): direct LAN (mode 6) → reverse direct (11) → P2P (7, pre-P2P
10; STUN hole punching) → VTDU relay (2, uses a relay token).

**Decryption is not in libCASClient.** NetStream hands a key to
`SYSTRANS_SetEncryptKey(handle, keyType, key, len)` (SystemTransform) or
`PlayM4_SetSecretKey(port, type, key, len)` (PlayCtrl). The key comes from the verification
code, the 0x2001/0x3101 `Key`, or the permanent key (NetStream StartPlay struct: +0x50
PermanentKeyMd5, +0x70 PermanentKey, +0x180 relay token, +0x1A2 base64 ProxyPlayKey).
pyEzvizApi documents the cipher as AES-128-ECB over the first 4096 bytes of each NAL;
`helpers/ezviz-cas/src/crypto.rs` implements that with the key source left selectable.
Optional ECDH media encryption (`SetClientPublicAndPrivateKey`, `SupportEcdh`) exists; the
helper does not enable it.

## Decision update: protocol path for streaming

pyEzvizApi (commit `d6b15d06`, Apache-2.0) now contains a complete pure-Python cloud stream
path: app login with MFA, `/v3/streaming/vtm` bootstrap, VTM/VTDU framing for live view,
SD-card playback relayed through VTM ("based on @adirgan's PR #266"), SD index discovery,
IMKH parsing (`streaming/media/header.py`, identical to our `imkh.rs` layout), media key
normalisation (`media_aes_key`: UTF-8 bytes, zero-padded/truncated to 16; AES-128-ECB) and
MPEG-PS framing. It is tested against real devices by its users.

Driving `CASClient_Start` instead needs the full 1456-byte `START_INFO` (server addresses,
tokens, keys, NAT settings at undocumented offsets) to be right on the first owner run;
a single wrong offset fails silently inside the library. **Judgment: the helper speaks the
protocol itself in Rust (port of pyEzvizApi, attributed), and keeps the libCASClient loader
for the low-IL selftest and as a cross-check of the recovered layouts.** This also keeps all
secrets in our process and removes the need to load Studio code for streaming at all.

## VTM stream client (live and SD playback)

Ported from pyEzvizApi (`streaming/cloud/protocol.py`, `playback.py`; Apache-2.0, commit
`d6b15d06`) into `helpers/ezviz-cas/src/vtm.rs`.

- **Transport.** Plain TCP to the VTM host/port from `pagelist` (`VTM{resourceId}`) or the
  stream URL. Every packet has an 8-byte big-endian header
  `[0x24, channel, len u16, seq u16, msgcode u16]` followed by the body.
- **Channels.** 0x00 message, 0x01 stream, 0x02 playback, 0x0a/0x0b encrypted message/stream.
  The encrypted channels are the ECDH transport. They are detected and refused
  (`VtmError::EncryptedTransport`), never decrypted.
- **Handshake.** `STREAMINFO_REQ` (0x13B) is a protobuf carrying the `ysproto://` URL, the
  client version `v3.6.3.20221124`, an optional proxy key and a timeout. `STREAMINFO_RSP`
  (0x13C) has these fields:
  - 1 `result` (0 = ok)
  - 2 `datakey`
  - 3 `streamhead` (base64 IMKH)
  - 4 `streamssn`
  - 5 `vtmstreamkey`
  - 7 `streamurl` (redirect)
  - 9 aes-md5
  - 11 peer public key

  A redirect reconnects to the new URL with the returned key, up to 3 times.
- **Keepalive.** `KEEPALIVE_REQ` (0x132) is sent periodically. A server `KEEPALIVE_REQ` is
  answered with 0x133.
- **Media.** Channel 0x01 for live, 0x02 for playback. Playback ends with the vendor trailer
  `24 6b 69 68 04 03 02 01`, which the client turns into `Eof`.
- **Message set.** The client sends nothing else: no PTZ, settings or command messages exist
  in it.
- **Playback URL.** It is the live URL with `cln=3`, without `vip`, plus
  `begin`/`end` (`YYYYMMDDTHHMMSSZ`), `serial`, `etp=1`, `rnd` and an optional cloud segment
  `lid`. Each seek opens a new stream for the new range, as pyEzvizApi does. Pausing means
  stopping the read; a paused stream ends when the VTM session times out.

## SD-card record index

`GET /v3/streaming/v2/records` with these parameters:

- `deviceSerial`
- `channelNo`
- `startTime`/`stopTime` (`YYYY-MM-DDTHH:MM:SS`)
- `size`

Payloads may be zlib-compressed and base64-encoded (`records.rs::decode_payload`). Inflation
is capped at 8 MB, and trailing data is rejected.

A full page (100 records) means the window was truncated. The window is split in half
recursively, pyEzvizApi style. Results are de-duplicated and sorted.

Budgets: 256 queries and 10 000 records. A window that is still full at 1 s is an error, not
a silent partial result.

Times are treated as UTC. This is unverified until the owner run: the camera may report
local time.

## Stream pipeline and encryption detection

`stream.rs` turns VTM media chunks into bridge-protocol §7.3 records:

1. An optional 40-byte IMKH prefix gives the codec hints.
2. The container is detected: MPEG-PS, or RTP (one RTP packet per VTM media body, version 2,
   not starting with an Annex B start code). RTP is depacketised by `rtp.rs`, ported from
   pyEzvizApi `_parse_cloud_rtp_packet`: payload types 96/99 are video, 104 (AAC) is dropped.
   H.264 single NAL, STAP-A and FU-A and H.265 single, AP and FU (including the EZVIZ
   continuation without FU header) are supported. Duplicate or reordered packets are dropped,
   a sequence gap discards the open fragment, and an AU ends on a timestamp change or the
   marker bit. The 90 kHz clock is unwrapped and converted to microseconds.
3. The PS is demuxed into AUs.
4. Each AU is decrypted with AES-128-ECB over the first 4096 bytes of each NAL body. The key
   is the `encryptkey` or the verification code, zero-padded.
5. The AUs go to `AuSink`.

**Whether the stream is encrypted** is decided from the stream itself, because the pure
protocol path has no `IsEncrypt` flag:

- An H.264 SPS with a known `profile_idc` and zero reserved bits, or an H.265 VPS with
  `vps_reserved_0xffff_16bits`, means the stream is clear.
- A parameter set that only becomes valid after decrypting in one of the header modes
  (`Encrypted`, `H264Clear`, `H265Clear`) means the stream is encrypted in that mode.

Video AUs before the decision are dropped and counted. After 64 undecidable AUs the stream is
marked `Undecidable` (wrong key). AAC is decrypted only when the stream is encrypted.

## Owner-run test

`ezviz-cas owner-test [--out FILE] [--seconds N] [--no-records] [--no-playback]` runs at the
caller's integrity level, since it loads no vendor DLL.

**Prompts.** The account, password and verification code are read with console echo off and
held only in `Secret`s.

**Feature code.** It is derived from `md5("camdeck-ezviz-cas:" + COMPUTERNAME)`, so the
account sees one stable terminal.

**Sequence:**

1. Login, followed on MFA (6002) by `send_code` and a code login.
2. `pagelist`.
3. `vtdutoken2`.
4. `encryptkey`.
5. Live via VTM for N seconds. Media is decoded in memory and never written.
6. The 24 h record index.
7. Up to N seconds of the newest recording.

**Output.** One JSON report with:

- step codes
- connection mode and redirects
- raw, video and audio byte counts
- codec
- AU and keyframe counts
- time to the first AU
- encryption verdict
- per-stream notes

Every secret the run touched is scrubbed from the report: credentials, MD5 of the password,
contact address, session ids, tokens, key, URLs, stream session fields, serials, resource ids
and the VTM host. `Report::write` refuses to write if any of them still appears.

## Bridge commands

`ezviz-cas live | playback --begin T --end T | search --begin T --end T` is the
non-interactive surface the bridge would drive (`helpers/ezviz-cas/src/bridge.rs`).

**Session on stdin.** The session arrives as one JSON line on stdin, up to 64 KiB: `api_host`,
`session_id`, optional `rf_session_id`, `feature_code`, `serial`, `channel` (default 1),
optional `key` and optional `pipe`. Nothing secret is ever on argv. The line buffer is wiped
after parsing.

**`live` and `playback`.** These run pagelist → vtdutoken2 → encryptkey (skipped if `key` was
given) → VTM. They then write §7.3 records to the named pipe the core created (`pipeName` in
`stream.open`), or to stdout when there is no pipe.

**Seek and stop.**

- Seek is a new `playback` with a new range, because VTM has no in-stream seek.
- Stop is the reader closing the pipe. The resulting write error ends the pump with exit 0.

**`search`.** This prints `{"records":[[b,e],...],"queries":n,"splits":n}`, which maps
directly onto `playback.list` segments.

**Offline proof.** End-to-end pump tests run over a scripted VTM server and assert:

- every AU is framed, and the stream ends on the playback trailer
- the client sends only STREAMINFO_REQ and the keepalive reply
- live ignores the playback channel
- a closed pipe stops cleanly
- refused or encrypted transports produce errors that never contain the URL token

## Path to a productised bridge

The helper no longer loads any vendor DLL, so it does not have to stay i686. It can build x64,
or move into `camdeck-bridge-ezviz`, which already links rustls; WinHTTP is used here only to
avoid a new dependency.

| Step | Estimate |
|------|----------|
| Wire `stream.open` (kind `pipe`, `pipeName`) to `live`; `playback.list` → `search`; `playback.open`/seek → `playback` restart; un-reserve §8 in bridge-protocol.md | 1–1.5 d |
| Fixes from the owner run (encryption mode, PS vs RTP framing, record-index timezone) | 0.5–2 d |
| Packaging (`package.ps1`, check-deps entry, signing) | 0.5 d |
| RTP AAC audio (PT 104) to `RecordType::Aac` | 0.5 d |
| **Total** | **≈ 2.5–4 d** |
| ECDH-encrypted VTM transport, only if the server demands it | +2–3 d |

The largest uncertainty is the owner run: until it reports the encryption verdict and the
first-AU timing from a real camera, the stream pipeline is proved only against synthetic
streams.

## Connect speed and VTM 5404 (v3.1)

The owner saw live tiles start slowly and some fail with VTM result 5404.

**What 5404 means.** pyEzvizApi and the app's own messages agree: the VTM could not reach the
device. The camera is offline, or it is a battery camera that is still waking up. 5405 is a
signalling timeout on the same path. pyEzvizApi retries both after 2 s. The other
`STREAMINFO_RSP` codes are final: 5406 and 5411 mean the stream token was rejected, 5409
means privacy mode is on, 5416, 5503, 5504 and 5546 mean too many viewers, and 5400, 5403
and 5407 mean a bad request.

**Why the helper got it.** The helper took the VTM address only from the pagelist, a copy
that can be stale. pyEzvizApi (`refresh_vtm=True`) asks
`GET /v3/streaming/vtm/{serial}/{channel}` for the current one. It reads
`streamServerConfig` (host is `externalIp`, then `domain`, then `internalIp`, plus `port`)
and turns channel 0 into 1.

**Fix (helper).**

- It asks `vtm/{serial}/{channel}` first and uses the pagelist copy only when that call
  fails.
- After 5404 or 5405 it tries twice more, 2 s apart, and refreshes the VTM before each try.
- Every `STREAMINFO_RSP` failure becomes a fixed line, `vtm: <what> (<code>)`.
- The bridge does not respawn on these codes, because the helper has already retried. The
  tile shows "camera offline" for 5404 and the error text for the others.

**Parallel cloud calls.** Pagelist, VTM info, VTDU token and encrypt key do not depend on
each other. They now run side by side, so the first frame waits for the slowest call rather
than the sum of all four.

**Stage timings (debug level, no ids).** The helper prints
`[ezviz-cas] stage <name> <ms>ms` on stderr. The bridge accepts only these fixed names and
a number, and logs them as `stream open stage {stage, ms}`. It adds its own `session` and
`spawn` timings.

| Stage | Where | Note |
|---|---|---|
| `session` | bridge | cloud session for the account; cached, so usually 0 ms |
| `spawn` | bridge | starting the helper process |
| `pagelist`, `vtm_info`, `token`, `encrypt_key` | helper | each cloud call |
| `cloud` | helper | the four calls together (parallel) |
| `vtm_start` | helper | VTM connect plus `STREAMINFO`, once per try |
| `first_packet` | helper | from helper start to the first media packet |

DLL init and the low-IL relaunch do not apply to live view or playback. The helper streams
in pure Rust, and the low-IL relaunch is used only by `selftest`.

**Before and after (owner to fill in on hardware).** The time is the number of seconds from
pressing play to the first frame, on the same camera and network.

| Case | EZVIZ app | Before (v3.0) | After (v3.1) |
|---|---|---|---|
| Mains camera, 1 tile | | | |
| Battery camera, asleep | | | |
| 9-tile grid, all tiles | | | |

**Follow-ups, not done here.**

- In 9- and 16-tile grids, a tile opens the main stream first. The grid then switches it to
  the sub stream about 0.5 s later, and the runner restarts the open, so one helper and one
  cloud session per tile are wasted and count against the viewer limit. Fix: open on the
  stream the layout will choose. `start_tile` needs the layout and must seed
  `AppState::chosen`.
- Reuse VTDU tokens across helper runs. The bridge would fetch and cache them and pass them
  in, which saves one round trip per open.
- Prefer LAN RTSP when the camera is on the same network and RTSP is enabled. Today this
  needs a separate LAN import.

## Open items

- Encrypted VTM transport (channels 0x0a/0x0b, ECDH) is refused. It is needed only if the
  server insists on it (`has_peer_key`).
- RTP audio (PT 104) is dropped.
- RTP with an encrypted NAL header: the RTP NAL type byte may be ciphertext, so codec
  sniffing then relies on the IMKH hint.
- Reduced-AES (`cipher_select = 1`) media is not supported.
- Record index timezone is pending the owner run.
