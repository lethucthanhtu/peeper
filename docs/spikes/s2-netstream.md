# Spike S2: driving EZVIZ Studio's NetStream from a CamDeck helper

Date: 2026-11-24. Time box: about 2 agent-days. Branch: `s2-netstream`.
Question: can a CamDeck helper load the NetStream, libCASClient and PlayCtrl copies that
EZVIZ Studio installed, and use them for remote live view and SD-card playback?

## Verdict: NO-GO (conditional)

- **Loading works.** Every DLL set loads in place, from a fresh low-integrity process
  whose working directory is outside the Studio folder. Nothing in the Studio folder
  changed in any run. `CASClient_InitLib`/`FiniLib` succeed without an account.
- **Driving does not work, at least not within the rules.** Every useful entry point
  takes undocumented C structs by value. libCASClient's are 0x154 to 0x5BC bytes. NetStream
  exposes a C++ plugin interface (an `hpr_string` ABI and a 17-method GUID vtable). Every
  real call also needs EZVIZ cloud tokens (session, ticket, vtduToken, OperationCode,
  PermanentKey). Recovering those layouts and the token flow means reverse engineering a
  proprietary cloud/P2P stack. AGENTS.md forbids that, and the work would not fit the time
  box either.
- **Recommendation:** take the design doc's fallback, the **EZOpenSDK** (official,
  documented, 120-day trial), for remote live view and SD playback. Keep the loader and
  sandbox code from this spike, because an OpenSDK helper needs the same 32-bit
  IPC/sandbox shape. Revisit NetStream only if EZVIZ publishes headers, or if OpenSDK
  licensing turns out to be unacceptable.

No live test was built. A live test would need hand-guessed struct layouts and cloud
tokens that no credential-free helper can obtain, so the owner has nothing to run.

## Q1: bitness, dependencies, loading

| Module | Arch | CRT / key imports |
|---|---|---|
| `hplugin\netstream\NetStream.dll` | x86 | VC90 CRT (WinSxS 9.0.30729.9635), hpr, hlog, libCASClient, SystemTransform, PlayCtrl, plus `opensslwrap`, `libcurl`, `libssl-1_1`, `libcrypto-1_1` **from the Studio root** |
| `hplugin\netstream\libCASClient.dll` (v2.18.7.202601103) | x86 | UCRT/VC140, ecdhCryption, hpr, hlog |
| `PlayCtrl.dll` (root and netstream) | x86 | VC runtime, SystemTransform, AnalyzeData |
| `EzvizPlayctrlProcess\win64\PlayCtrl.dll` | **x64** | the only 64-bit module |

- A **32-bit host is mandatory** (the win64 PlayCtrl only decodes and cannot fetch
  streams). CamDeck is 64-bit, so a productised bridge is a separate i686 process plus IPC.
- These DLLs exist in both the root and the netstream folder: `hlog`, `hpr`,
  `libGetHDSign`, `SystemTransform`, `AnalyzeData`. Load `libCASClient` from netstream
  first so the netstream copies get pinned. Then add the root folder to the search path for
  the curl/OpenSSL set. Load order matters, and a Studio update could break it.
- Method (`spikes/s2/probe.c`): `SetDefaultDllDirectories(DEFAULT_DIRS)` plus
  `AddDllDirectory(netstream)`, with the root added through `S2_EXTRA_DIRS`, then
  `LoadLibraryExW(fullpath, SEARCH_DLL_LOAD_DIR|DEFAULT_DIRS)`. The cwd and PATH are never
  searched and nothing is copied.
- Sandbox: `probe sandbox ...` relaunches the probe with a Low-IL token (S-1-16-4096), so
  it cannot write into the Studio folder even if a DLL tries to. The cwd/TMP is
  `spikes/s2/scratch/run`, labelled low.
- Guard (`spikes/s2/run.sh`, `snapshot.ps1`): before and after every run, it snapshots
  the whole Studio folder (path, size and mtime for all 610 files) and diffs. **Zero diffs
  in all 10 guarded runs.** Caveat: EzvizStudio.exe (PID 3756) was already running in the
  owner's session; I did not start it and never touched it. Between runs it rewrote four
  of its own `cef\cef\cache\*\data_1` files (same sizes, new mtimes). The probe never loads
  CEF, and the final snapshot matches the snapshot taken after the last run exactly.

Results: x86 netstream set loaded OK, x86 root PlayCtrl loaded OK, x64 win64 PlayCtrl
loaded OK (64-bit probe). NetStream failed with error 126 until the root was added to the
search path.

## Q2: API surface and call order (static analysis, partly guessed)

### libCASClient (132 exports, flat C, mostly stdcall)

| Export | Convention / stack bytes | Notes |
|---|---|---|
| `CASClient_InitLib` / `FiniLib` | cdecl, no args, returns 0 = OK | **verified live** |
| `CASClient_setLogPrint` | stdcall 8 | arg0 (byte) turns on printf logging; verified |
| `_CASClient_GetVersion@0` | stdcall, returns `char*` | verified: `v2.18.7.202601103` |
| `_CASClient_SetLogCallBack@4` | callback | |
| `CreateSession` / `CreateSessionEx` | 0xC / 0x10 | message callback, user data |
| `DestroySession` | 4 | |
| `SetMessageHandler` | 8 | |
| `GetDevOperationCode` | 0x58 | struct by value |
| `GetDevPermanentKey` | 0x54 | struct by value |
| `InviteRealStreamStart` / `Stop` | 0x174 / 0x154 | live view, **struct by value** |
| `VerifyAndInviteStreamStart` | 0x38 | |
| `SearchRecordFile` | 0x174 | SD record search |
| `PlaybackStart` | 0x5BC (1468 bytes) | SD playback |
| `PlaybackStop/Pause/Resume` | 4 | |
| `PlaybackSeek` / `PlaybackContinue` | 0x10 / 0xC | |
| `PtzCtrl` | 0x180 | **never called** (no camera movement) |

Inferred call order: `InitLib` → `CreateSession(cb)` → (cloud: get ticket and vtduToken)
→ `GetDevOperationCode` / `GetDevPermanentKey` → `InviteRealStreamStart(session, struct{serial,
channel, stream type, CAS/STUN ip:port, device inner/outer ip:ports, OperationCode, key,
ticket, vtduToken, ...})` → data arrives through the session callback → `InviteRealStreamStop`
→ `DestroySession` → `FiniLib`. Playback does the same with `SearchRecordFile` /
`PlaybackStart` (times formatted `%04d%02d%02dT%02d%02d%02dZ`).

Connection mode order, from log strings: **Direct (LAN) → UPnP → P2P (UDT/KCP; p2pv3
"ezrtc" over DTLS) → VTDU relay** (`%svtdutoken?ssid=%s&sn=%s&cno=%d`).

Credentials or tokens a real call needs: cloud `sessionId`/clientSession (from the account
login), ticket, vtduToken, OperationCode, PermanentKey (plus MD5), the device verification
code, serial and channel, CAS and STUN endpoints, and the device's LAN and WAN addresses.

### NetStream.dll (Studio's high-level wrapper)

- Single export: `HPLUGIN_GetPluginInterface`. It returns a table of 7 function pointers:
  Init, Uninit, CreateInstance, DestroyInstance, `QueryInterface(inst, const char* iid,
  void** out)`, GetPluginInfo, GetPluginVersion.
- The instance's interfaces: `"IKEY_IPLUGIN"`, `"IKEY_IACTION"` (12 stubs plus one real
  method) and `"{A4ABB790-9C4B-4265-B280-DC39535252A5}"` (17 methods; their args include
  `hpr::hpr_string` objects, a VC90 C++ ABI, and stack sizes up to 0x20).
- Action names inside: AllocSession, FreeSession, SetDataCallBack, StartPreConnection(Ex),
  StartPreview, StartRecord (playback), SetNextRecordInfo, StartRecSearch,
  ParsePisaUrlPlayback, StartTalk/StopTalk, SetStunInfo, GetDevOperationCodeAndKey,
  GetFormatProgress.
- NetStream makes its own cloud HTTP calls (libcurl, embedded appsecret). It reads
  `localconfigV17.xml`, `config.xml` and `soundconfig.xml` **next to its module**, and may
  write them there too. The low-IL sandbox blocks that, but a production bridge would have
  to sandbox it the same way.
- Driving it needs the `hpr_string` layout from the VC90 STL era, plus the argument
  semantics of 17 undocumented methods. That is RE work, so it was not pursued.

## Q3: decryption and stream format

- **libCASClient does not decrypt.** Decryption with the verification code happens in
  NetStream's `CStreamConvert`, which goes through **SystemTransform**
  (`SYSTRANS_SetEncryptKey`) or **PlayCtrl**
  (`PlayM4_SetSecretKey(LONG port, LONG keyType, char* key, LONG len)`, stdcall;
  also `MP_SetDecryptKey`).
- Wire and container format: Hikvision private stream. It starts with a 40-byte `IMKH`
  header, then carries RTP → **MPEG-PS** with H.264 or H.265 video (G.711 or AAC audio).
- FFmpeg: once SystemTransform has decrypted and remuxed it to PS (or PlayCtrl has decoded
  it), FFmpeg can very likely demux the PS (Hik PS is close to standard). **Unverified**,
  because there was no live stream. Raw encrypted frames cannot be decoded without the key
  step. pyEzvizApi suggests AES-CBC framing (unverified, third-party RE).

## Q4: credential-free helper

`probe cas-init` (i686 C, MSVC) runs `setLogPrint(1)` → `GetVersion` → `InitLib` = 0 →
sleep 3 s → `FiniLib` = 0. It works in the low-IL sandbox, writes no files, and the Studio
folder stayed unchanged. Going further needs `CreateSession` plus a struct-by-value
invite, which needs cloud tokens and recovered layouts, so the helper stops there.

## Q5: live test

Not built (see the verdict). A helper that prompts for credentials still could not build
the 372 to 1468-byte invite structs correctly without reverse engineering, and guessed
layouts risk crashes or wrong requests against the owner's real account. The owner has
nothing to run.

## Q6: risks and estimate

Risks if NetStream were productised anyway:
- **Studio updates** replace DLLs, struct layouts and load order without notice
  (libCASClient carries a 2026-01 build stamp). A bridge would break silently.
- **Legal/ToS:** it depends on undocumented vendor internals, and AGENTS.md forbids
  reimplementing RE'd protocols. Loading in place is allowed (owner permission
  2026-11-24), but the struct/token work is the grey zone.
- **Stability:** by-value struct mistakes crash the helper process, and the DLLs are
  multi-threaded with VC90/UCRT CRTs mixed in one process.
- **32-bit IPC:** this cost applies to both NetStream and OpenSDK (OpenNetStream.dll is
  also x86). It maps well onto bridge-protocol §7.3 (`pipe` stream: core creates the pipe,
  helper writes `[u32 len][u8 type][u64 pts_us][payload]` AUs).
- Duplicate DLLs and config files next to modules: sandboxing is needed.

Estimate to productise (helper bridge with a `pipe` stream plus `playback.list/open`):

| Path | Estimate | Confidence |
|---|---|---|
| NetStream (RE layouts, token flow, decrypt, PS→AU demux, pipe, playback) | 10–15 agent-days, plus ongoing breakage on Studio updates | low; blocked by the RE rule |
| **EZOpenSDK** (documented `OpenSDK_InitLib`, `AllocSessionEx`, `StartRealPlayEx`, `StartPlayBackEx`, data callback, PS→AU demux, pipe, playback list) | 5–8 agent-days, including a 1-day spike to confirm the data-callback format | medium |

## Spike artefacts

`spikes/s2/` holds `probe.c` (loader, low-IL sandbox, `cas-init`), `build.cmd` (MSVC
x86/x64), `run.sh` (guarded run with before/after Studio-folder snapshot diff) and
`snapshot.ps1`. These are reusable for an OpenSDK helper spike. Scratch output went to
`spikes/s2/scratch/` (gitignored) and was deleted. No tools were installed (I used the
existing MSVC in `E:\Applications\VSBuildTools` and LLVM in `E:\Applications\LLVM`).
