# Follow-up: bridge sandbox hardening

Out of scope for ADR-0018 (manifest-driven bridges). Recorded here so the next worker can
pick it up. Source: `tools/specs/v3/research-arch-review.md`, security notes, item 7.

Today a bridge runs with the user's full rights inside a Job Object (memory cap, kill on
close). It can read any file the user can and open any socket.

## Proposed steps

1. **Restricted token or AppContainer.** Start each bridge with a restricted token (drop
   admin SIDs, low integrity) or inside an AppContainer with only `internetClient`. Give it
   read access to its own folder and read/write access to its `dataDir` only.
2. **Network allow-list from the manifest.** Add `network = ["*.ezvizlife.com", ...]` to
   `bridge.toml`. Enforce with Windows Filtering Platform per AppContainer SID, or at least
   log a warning when the bridge connects elsewhere.
3. **Manifest and executable hash.** Record SHA-256 of `bridge.toml` and the `exec` file at
   package time (`package.ps1`) and refuse to start a bridge whose hash changed, unless the
   user re-approves it.
4. **Helpers.** `ezviz-cas.exe` (i686) inherits the bridge's token; it needs its own audit
   of the vendor DLLs it loads.
5. **Secrets in memory.** Bridges and the core do not zeroize secrets. Add `zeroize` to
   `secrecy` users once the dependency review allows it.
6. **Downloads.** FFmpeg and mediamtx downloads are not hash-checked; pin hashes in the
   download scripts.

## Test plan

- A bridge that tries to read `%USERPROFILE%\Documents` fails with access denied.
- A bridge that connects to a host outside its allow-list is blocked or logged.
- Changing one byte of a bridge exe makes the app refuse to start it and say why.
