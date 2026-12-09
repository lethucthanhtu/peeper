# Development guide

This guide covers everything you need to build, test and extend Peeper.

## Prerequisites

All tools and outputs must live on the **E: drive**. Never put build artefacts, caches or tool
installations on C:.

| Tool | Where it goes | Notes |
|------|---------------|-------|
| Rust toolchain (rustup) | `E:\Applications\Rust\rustup` | Channel 1.100.0, components `rustfmt`, `clippy`, profile `minimal`. |
| Cargo home | `E:\Applications\Rust\cargo` | Set by `env.ps1`. |
| MSVC Build Tools + Windows SDK | Visual Studio Installer → Individual components | Required for the `x86_64-pc-windows-msvc` target. |
| LLVM (libclang) | `E:\Applications\LLVM\bin` | For `bindgen` in crates that need it. |
| FFmpeg (pinned) | `E:\...\tools\ffmpeg` | Downloaded by `scripts\fetch-tools.ps1`. LGPL shared build from BtbN. |
| MediaMTX (for local tests) | `E:\...\tools\mediamtx` | Downloaded by `scripts\fetch-tools.ps1`. |
| WiX Toolset 6 | `E:\Applications\WiX\6.0.2` | For the MSI installer. |

The repository `.gitignore` ignores `tools/`, so every developer runs `fetch-tools.ps1` once.
Every tool, with its version, location and official source, is listed in [tooling.md](tooling.md).
Pull requests and pushes to `main` also run `scripts\check.ps1` on GitHub Actions; see
[process.md](process.md).

## Environment setup

Every shell that runs `cargo` must dot-source `scripts\env.ps1`:

```powershell
. scripts\env.ps1
```

It is idempotent and sets:

- `RUSTUP_HOME`, `CARGO_HOME` to their E: locations.
- `CARGO_TARGET_DIR` to `E:\Applications\CargoTarget\camdeck\<worktree-name>` (one folder per
  git worktree so parallel builds do not block each other).
- `TMP` and `TEMP` under that target dir.
- `CAMDECK_TOOLS` to the repo-local `tools/` or the shared folder next to the git common
  directory.
- `FFMPEG_DIR = $CAMDECK_TOOLS\ffmpeg`
- `LIBCLANG_PATH = E:\Applications\LLVM\bin`
- `CAMDECK_DECODE = cpu`
- `CARGO_INCREMENTAL = 0` (incremental caches are the largest part of `target/` and each
  worktree is built once).
- Validates that all paths are on E:.
- Verifies that `$FFMPEG_DIR\bin\avcodec-63.dll` exists.

The pinned FFmpeg DLLs are:
`avcodec-63.dll`, `avformat-63.dll`, `avutil-61.dll`, `swscale-10.dll`, `swresample-7.dll`.

## First-time setup

```powershell
scripts\fetch-tools.ps1      # downloads FFmpeg and MediaMTX into tools\
. scripts\env.ps1            # sets the environment
scripts\check.ps1            # runs the full CI pipeline; must pass before you merge
```

## Build and run

```powershell
# Full package layout (release)
scripts\package.ps1

# Debug build, layout only (no rebuild)
scripts\package.ps1 -Profile debug -NoBuild

# Run peeper.exe from the layout
$target = $env:CARGO_TARGET_DIR
& "$target\release\peeper.exe"
```

`package.ps1` builds `peeper.exe`, then each bridge crate and its helpers in separate cargo
runs (ADR-0012 keeps `peeper.exe` free of TLS). The output layout is:

```text
<target>\<profile>\peeper.exe
<target>\<profile>\av*.dll, sw*.dll   (FFmpeg, copied from tools\ffmpeg\bin)
<target>\<profile>\bridges\ezviz\bridge.toml
<target>\<profile>\bridges\ezviz\camdeck-bridge-ezviz.exe
<target>\<profile>\bridges\ezviz\ezviz-cas.exe
<target>\<profile>\bridges\imou\bridge.toml
<target>\<profile>\bridges\imou\camdeck-bridge-imou.exe
...FFmpeg DLLs and THIRD_PARTY_NOTICES.md...
```

## The check pipeline

Run `scripts\check.ps1` before every merge. It stops at the first failure. The 15 steps are:

1. **fmt** — `cargo fmt --all -- --check`
2. **clippy** — `cargo clippy --workspace --all-targets --all-features -- -D warnings`
3. **typos** — spelling check with `typos`
4. **machete** — unused dependency detection with `cargo machete src tests helpers`
5. **check bridge without host** — `cargo check -p camdeck-bridge --no-default-features`
6. **build test binaries** — builds `camdeck-bridge-testkit`, `camdeck-app` and every bridge
   crate in its own `cargo build` (ADR-0012).
7. **helper fmt/clippy/test/build** — for every bridge helper (e.g. `ezviz-cas`) in its own
   workspace and target triple.
8. **package layout (debug)** — `package.ps1 -Profile debug -NoBuild` to verify the file layout.
9. **per-bridge conformance** — runs `camdeck-bridge-conformance.exe` against each bridge
   binary with its `fake.json` fixture.
10. **nextest (workspace)** — `cargo nextest run --workspace --all-features` excluding
    bridge crates, with `CAMDECK_REQUIRE_HELPER=1`.
11. **nextest (per bridge)** — `cargo nextest run -p <bridge> --all-features` with
    `CAMDECK_REQUIRE_CONFORMANCE=1`.
12. **deny** — `scripts\deny.ps1` (cargo-deny with bridge crates injected into the `rustls`
    wrappers list; ADR-0012).
13. **audit** — `cargo audit`
14. **check-deps** — `scripts\check-deps.ps1` (shape checks deny.toml cannot express).
15. **third-party notices** — verifies `THIRD_PARTY_NOTICES.md` mentions the correct FFmpeg
    version, DLLs, source URL and that the shipped build is LGPL (not GPL).

All steps run under Windows PowerShell 5.1 and pwsh 7.

## Crate layout

The workspace has 11 members (see `Cargo.toml`):

| Crate | Role |
|-------|------|
| `camdeck-app` | `peeper.exe` binary: egui UI, state, i18n, gamepad, app wiring. |
| `camdeck-core` | Domain types, provider traits, `SecretStore` trait, error types. |
| `camdeck-media` | RTSP client (`retina`), FFmpeg decode/encode/render, recording. |
| `camdeck-lan` | In-process `lan` provider: RTSP, ONVIF, WS-Discovery, presets. |
| `camdeck-bridge` | Bridge host: manifest (`bridge.toml`), supervisor, protocol client. |
| `camdeck-config` | `config.toml`/`layout.toml` models, data folder, Credential Manager store. |
| `camdeck-bridge-sdk` | Shared helpers for writing bridges. |
| `camdeck-bridge-ezviz` | EZVIZ bridge (TLS via `rustls`+`ring`, 32-bit `ezviz-cas` helper). |
| `camdeck-bridge-imou` | Imou/Dahua/Lechange bridge (`appKey` login). |
| `camdeck-bridge-testkit` | `camdeck-bridge-fake` and `camdeck-bridge-conformance` test binaries. |
| `tests` | Integration tests (`camdeck-tests` package). |

Binary names come from `[[bin]]` in each crate's `Cargo.toml`:
- `peeper` (from `camdeck-app`)
- `gen-schema` (from `camdeck-app`)
- `camdeck-bridge-ezviz`
- `camdeck-bridge-imou`
- `camdeck-bridge-fake`
- `camdeck-bridge-conformance`

## Adding a new bridge

See [bridges/new-bridge.md](bridges/new-bridge.md). In short:

1. Create a new crate in `src/` with a `bridge.toml` (manifest).
2. Implement the `camdeck-bridge/1` protocol over stdio (JSON-RPC 2.0, Content-Length framing).
3. Add capabilities your bridge supports (live, ptz, snapshot, audio, playback, discovery, events).
4. Ship helper executables via `[package.metadata.camdeck.helpers]` in `Cargo.toml`.
5. Add a `fixtures/fake.json` with a fake account for conformance tests.
6. The scripts will discover it automatically (ADR-0018).

## Testing conventions

- **No real credentials in tests.** Use the fake fixtures only. The rule from `AGENTS.md`
  verbatim: "Tests use fake credentials only. Real credentials come from the user secret
  store at runtime (Windows Credential Manager / DPAPI)."
- Unit tests live next to the code.
- Integration tests are in `tests/` (package `camdeck-tests`).
- `camdeck-bridge-testkit` provides two binaries:
  - `camdeck-bridge-fake` — a conforming fake bridge with flags for crash/hang/leak/slow
    scenarios (`--crash-after`, `--hang`, `--stdout-garbage`, `--leak-secret`, `--slow-ping`,
    `--print-env`, `--stderr-flood`, `--reply-to-notifications`, `--crash-on-eof`, `--stream-pipe`).
  - `camdeck-bridge-conformance` — runs the 17 checks from `bridge-protocol.md §13` against a
    real bridge binary (`--bridge`, `--fixture`, `--only`, `--bridge-arg`).
- WireMock is used for ONVIF SOAP mocking in `camdeck-lan` tests.
- Set `CAMDECK_REQUIRE_HELPER=1` to run tests that need the 32-bit `ezviz-cas` helper.
- Set `CAMDECK_REQUIRE_CONFORMANCE=1` to run bridge conformance checks inside nextest.

## Commit conventions

Use [Conventional Commits](https://www.conventionalcommits.org/):

```
feat: add tap-to-point PTZ mode
fix: handle ONVIF GetStreamUri fallback
test: add conformance check for PTZ preset rename
docs: update user guide for clip export
chore: bump ffmpeg-sys-next to n9.0.2
```

Scope is optional but encouraged for larger areas: `feat(app):`, `fix(lan):`, etc.

## Data folder at runtime

Peeper keeps all its state in one data folder (`camdeck_config::paths::DataDir`):

```text
<data dir>
  config.toml           cameras, media, snapshot and recording folders, notifications, gamepad, bridges
  layout.toml           grid size, page -> tile -> device id, fullscreen tile
  import-done.toml      marker for the one-time EZVIZ Studio import
  logs\                 log files
  bridges\<id>\         per-bridge working data
  snapshots\            default snapshot folder
```

The data dir is resolved like this:

1. If `CAMDECK_HOME` is set and not empty, that folder is used.
2. Otherwise `<folder of peeper.exe>\data`.

Peeper creates the folder and writes a `.write-test` file to prove it is writable. If that
fails it shows a message box with the path and exits with code 2. There is no fallback to
another location. The MSI never packages the data folder.

The brand presets (`ezviz-h8c`, `dahua-imou`, `generic`) are embedded in the binary from
`src/camdeck-lan/presets.toml`; they are not copied to the data folder. Bridges are loaded
from `<folder of peeper.exe>\bridges\<id>\`.

## Key environment variables

| Variable | Purpose |
|----------|---------|
| `CAMDECK_HOME` | Override data directory. When set, the Studio importer does not search the default EZVIZ Studio folders. |
| `CAMDECK_STUDIO_DIR` | Folder the Studio importer reads instead of the default EZVIZ Studio folders. Read by debug builds, and by release builds only when `CAMDECK_HOME` is set. |
| `CAMDECK_DECODE` | `cpu` forces CPU decode. Any other value or unset leaves the automatic path (GPU D3D11VA when available). `env.ps1` sets `cpu`. |
| `CAMDECK_LOG` | Log level filter; overrides the `level` in `config.toml`. Default `info`. |
| `CAMDECK_TOOLS` | Override the shared tools folder. |
| `CAMDECK_FAULT` | Fault injection (for example `device_lost_after=N`); only in builds with the `fault-injection` feature. |
| `CAMDECK_TARGET_DIR` | Override `CARGO_TARGET_DIR`. |
| `CAMDECK_CI` | `1` = CI mode, set by the GitHub workflows. `env.ps1`, `fetch-tools.ps1`, `fetch-wix.ps1` and `installer-smoke.ps1` then use the runner's own rustup/cargo homes, a target folder inside the checkout and the runner's LLVM instead of E: paths. Unset locally; local behaviour is unchanged. |
| `CAMDECK_WIX` | Folder with the unpacked WiX 6 files (`installer.ps1` and `fetch-wix.ps1`). Default `E:\Applications\WiX\6.0.2`. |
| `PEEPER_SYNC_URL`, `PEEPER_SYNC_ANON_KEY` | Sync service URL and public anon key. Compile-time for every build, and also read at run time by debug builds. See [Sync service (optional)](#sync-service-optional). |
| `CAMDECK_REQUIRE_HELPER` | `1` = run tests that need `ezviz-cas`. |
| `CAMDECK_REQUIRE_MODEL` | `1` = fail, instead of printing `SKIPPED`, when `models\yolox_nano.onnx` is absent (not set by `check.ps1`; nextest shows the line only with `--no-capture`). |
| `CAMDECK_REQUIRE_CONFORMANCE` | `1` = run bridge conformance inside nextest. |
| `FFMPEG_DIR` | FFmpeg bin folder (set by `env.ps1`). |
| `LIBCLANG_PATH` | libclang for bindgen (set by `env.ps1`). |
| `CARGO_INCREMENTAL` | `0` by default (set by `env.ps1`). |

## Sync service (optional)

The Peeper account (ADR-0051) signs in with Google through a Supabase project. A build has it only
if it knows two values:

| Variable | Value |
|----------|-------|
| `PEEPER_SYNC_URL` | `https://<project-ref>.supabase.co`. Must be `https`. |
| `PEEPER_SYNC_ANON_KEY` | The project's public anon key. |

- They are read at compile time with `option_env!`. An empty value counts as unset. Set both
  before `cargo build` or `scripts\package.ps1` to get a build with sync.
- A debug build also reads the same two names from the runtime environment, and they override the
  compiled values. A release build ignores the runtime environment.
- Without both values the app uses `DisabledSyncService` and Settings says sign-in is not
  available. Tests never need them: they use the fake service and an in-process mock server.
- Never commit the values. CI reads them from the GitHub repository variables of the same names
  (`.github/workflows/release.yml`).

To create the Supabase project and the Google client, follow [sync-setup.md](sync-setup.md). The
request contract is in [sync-backend.md](sync-backend.md).

## Internationalization

UI strings are in `src/camdeck-app/src/i18n/`:
- `mod.rs` — key enum (`Key`), `Lang` enum (`Vi=0`, `En=1`), `LanguagePref` (`Vi`, `En`, `System`), `tr!` macro.
- `en.rs` and `vi.rs` — exhaustive lookup tables generated by `define_keys!` macro.

To add a language: new table module + `Lang` variant + match arm in `tr`. The compiler
enforces exhaustiveness.

## Useful scripts

| Script | What it does |
|--------|--------------|
| `scripts\env.ps1` | Sets the build environment (dot-source it). |
| `scripts\fetch-tools.ps1` | Downloads pinned FFmpeg and MediaMTX into `tools/`. |
| `scripts\package.ps1` | Builds `peeper.exe` and all bridges, lays out the package. |
| `scripts\check.ps1` | Full CI pipeline (run before merge). |
| `scripts\bridges.ps1` | Discovers bridge crates by `bridge.toml` (ADR-0018). |
| `scripts\deny.ps1` | Runs `cargo deny` with bridge crates injected. |
| `scripts\check-deps.ps1` | Dependency shape checks deny.toml cannot express. |
| `scripts\dev-mtx.ps1` | Starts a local MediaMTX with looped media fixtures for manual testing. |
| `scripts\gen-media-fixtures.ps1` | Generates the committed media fixtures. |
| `scripts\fetch-wix.ps1` | Downloads WiX 6 from the official NuGet packages, checking a pinned SHA-256 for each. CI uses it; locally WiX is already on E:. |
| `scripts\installer.ps1` | Builds the WiX MSI. |
| `scripts\installer-smoke.ps1` | Smoke-tests the MSI. |
| `scripts\release.ps1` | Publishes a built MSI as a GitHub release from a developer machine (see [release.md](release.md); CI does the same on a `v*` tag). |
| `scripts\brand-export.py` | Exports brand bitmaps for the installer. |