# Tooling inventory

Every tool the Peeper build, checks, installer and CI use. "Local" is a developer machine
(everything on E:, see [development.md](development.md)); "CI" is a GitHub-hosted runner. Pins
live in the scripts named in the last column, so change the version there and in this table in
the same commit.

## Local machine

| Tool | Version | Location | Official source | Purpose | Pinned in |
|------|---------|----------|-----------------|---------|-----------|
| Rust (rustc, cargo, rustfmt, clippy) | 1.100.0 | `E:\Applications\Rust\rustup`, `E:\Applications\Rust\cargo\bin` | <https://rustup.rs> | Compiler, formatter, lints | `rust-toolchain.toml` |
| rust-std targets | `x86_64-pc-windows-msvc`, `i686-pc-windows-msvc` | `E:\Applications\Rust\rustup` | `rustup target add` | The app, and the 32-bit `ezviz-cas` helper | `scripts\check.ps1` |
| cargo-nextest | 0.9.152 | `E:\Applications\Rust\cargo\bin` | <https://nexte.st> | Test runner | none (latest) |
| cargo-deny | 0.22.0 | `E:\Applications\Rust\cargo\bin` | <https://github.com/EmbarkStudios/cargo-deny> | Licences, bans, sources | `deny.toml` |
| cargo-audit | 0.23.0 | `E:\Applications\Rust\cargo\bin` | <https://github.com/rustsec/rustsec> | RustSec advisories | none (latest DB) |
| cargo-machete | 0.10.1 | `E:\Applications\Rust\cargo\bin` | <https://github.com/bnjbvr/cargo-machete> | Unused dependencies | none |
| typos | 1.52.2 | `E:\Applications\Rust\cargo\bin` | <https://github.com/crate-ci/typos> | Spell check | `_typos.toml` |
| MSVC Build Tools + Windows SDK | Visual Studio Build Tools (current installer) | `E:\Applications\VSBuildTools` | <https://visualstudio.microsoft.com/downloads/> | Linker and C runtime for the msvc targets | none |
| LLVM (libclang) | 23.1.6 | `E:\Applications\LLVM\bin` | <https://github.com/llvm/llvm-project/releases> | `bindgen` for the FFmpeg bindings | `scripts\env.ps1` path |
| Git for Windows (with Git Credential Manager 2.6.1) | 2.51.2 | `E:\Applications\Git` | <https://git-scm.com/download/win> | Version control | none |
| PowerShell 7 | 7.6.10 | `C:\Program Files\PowerShell\7` (pre-existing, not installed for Peeper) | <https://github.com/PowerShell/PowerShell/releases> | Runs `scripts\*.ps1` | none |
| FFmpeg (LGPL shared build, BtbN) | n9.0.2 (month-end autobuild 2026-10-31) | `<repo>\tools\ffmpeg` | <https://github.com/BtbN/FFmpeg-Builds/releases> | Decode, remux, bundled DLLs | `scripts\fetch-tools.ps1` (SHA-256) |
| MediaMTX | 1.21.4 | `<repo>\tools\mediamtx` | <https://github.com/bluenviron/mediamtx/releases> | Local RTSP server for tests | `scripts\fetch-tools.ps1` (SHA-256) |
| YOLOX-nano model | 0.1.1rc0 | `<repo>\tools\models` | <https://github.com/Megvii-BaseDetection/YOLOX/releases> | Object detection model shipped in the MSI | `scripts\fetch-tools.ps1` (SHA-256) |
| WiX Toolset | 6.0.2 | `E:\Applications\WiX\6.0.2` | <https://www.nuget.org/packages/wix> and the two `wixtoolset.*.wixext` packages | Builds the MSI | `scripts\fetch-wix.ps1` (SHA-256) |
| .NET runtime | 8.0.14, 9.0.20, 10.0.15 | `C:\Program Files\dotnet` (pre-existing) | <https://dotnet.microsoft.com/download> | Runs `wix.dll` (any runtime 6 or later, `DOTNET_ROLL_FORWARD=Major`) | none |
| GitHub CLI (`gh`) | 2.103.3 | `C:\Program Files\GitHub CLI` (pre-existing) | <https://github.com/cli/cli/releases> | `scripts\release.ps1`, release and run inspection | none |
| actionlint | 1.7.12 | `E:\Applications\actionlint` | <https://github.com/rhysd/actionlint/releases> (`actionlint_1.7.12_windows_amd64.zip`, SHA-256 `6e7241b5...22f6e9` checked against the release checksums file) | Lints `.github/workflows\*.yml` | this file |

Notes:

- The `x86_64-unknown-linux-gnu` and `aarch64-apple-darwin` rust-std components were already in
  `E:\Applications\Rust\rustup`. They were used once, to find out which crates build off Windows
  (the list in [process.md](process.md)); nothing depends on them.
- `gh`, `dotnet` and PowerShell 7 are older installs on C: and predate the "tools on E:" rule.
  Nothing new was installed on C:.
- actionlint runs without `shellcheck` and `pyflakes`, so it checks workflow syntax,
  expressions, contexts and action inputs, not the shell inside `run:` blocks.

Run actionlint from the repo root:

```powershell
E:\Applications\actionlint\actionlint.exe
```

## CI (GitHub-hosted runners)

CI installs its own copies; nothing here touches a developer machine. Third-party actions are
pinned to a full commit SHA with a version comment, and Dependabot raises the update pull
requests ([dependabot.yml](../.github/dependabot.yml)).

| Item | Version | Source | Purpose |
|------|---------|--------|---------|
| `windows-latest`, `ubuntu-latest`, `macos-latest` | image of the day | GitHub-hosted runners | Where jobs run |
| Rust toolchain | 1.100.0 (`rust-toolchain.toml`) | `rustup toolchain install` | Same compiler as local |
| LLVM | the runner's (`C:\Program Files\LLVM\bin`) | Preinstalled on the Windows image | `bindgen` |
| actions/checkout | v7.0.1 | <https://github.com/actions/checkout> | Checkout |
| actions/cache (`restore` and `save`) | v6.1.0 | <https://github.com/actions/cache> | CI only: the `tools\` cache, keyed on the file that holds the pins and saved right after the checksum-verified download. The release workflow uses no caches |
| Swatinem/rust-cache | v2.9.3 | <https://github.com/Swatinem/rust-cache> | CI only: cargo registry and `target` cache, saved from `main` only |
| taiki-e/install-action | v2.90.13 | <https://github.com/taiki-e/install-action> | cargo-nextest, cargo-deny, cargo-audit, cargo-machete, typos (checksum-verified downloads; versions come from the action's own manifests) |
| actions/upload-artifact | v7.0.2 | <https://github.com/actions/upload-artifact> | Hands the MSI from the build job to the publish job |
| actions/download-artifact | v8.0.2 | <https://github.com/actions/download-artifact> | Same, in the publish job |
| GitHub CLI | preinstalled | Runner image | `gh release create` in the publish job |
| WiX Toolset | 6.0.2 | `scripts\fetch-wix.ps1` | Builds the MSI in the release workflow |
