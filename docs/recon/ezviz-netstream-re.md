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

<!-- Sections below are filled in as the RE strands land. -->
