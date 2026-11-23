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
