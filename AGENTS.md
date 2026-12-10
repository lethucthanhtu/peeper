# AGENTS.md — rules for every agent working on CamDeck

CamDeck is "Beeper for cameras": ONE lightweight Windows desktop app that shows
and controls cameras of EVERY brand. It replaces EZVIZ Studio
(`E:\Applications\Ezviz Studio`, Qt4 + QtWebKit + CEF, 32-bit, ~750 MB on disk)
for the owner's cameras (2x EZVIZ H8c), with the goals: less RAM, faster start,
smoother video, and every brand in one place (Imou/Dahua next).

Approved architecture (approach C, owner-approved 2026-11-22):
- Language: Rust.
- Standard protocols (RTSP, ONVIF, documented local HTTP APIs) run IN-PROCESS as
  provider modules — this covers most cameras and keeps RAM low.
- Proprietary / cloud brands run as OUT-OF-PROCESS "bridges" (like Beeper
  bridges) speaking one stable, versioned CamDeck bridge protocol. A bridge may
  be written in any language; a crashing bridge must never crash the app.
- Both kinds implement the same capability model (live, ptz, snapshot, audio,
  playback, discovery, events), so the UI never knows which brand it talks to.

Decision policy: agents decide technical details themselves and record them
(ADR in `docs/adr/`). Escalate to the owner only for: product scope/vision,
money, legal/ToS risk, irreversible or outward-facing actions.

Status: UNDER CONSTRUCTION. Nobody uses it until the owner says it is done.

## Hard rules
- Work only inside your assigned worktree/folder. Never merge, push, or touch
  `main` unless the coordinator tells you to.
- Never modify `E:\Applications\Ezviz Studio` or `E:\Applications\Craft Anything`
  (read-only evidence / tooling). Never run EzvizStudio.exe, its updater, or its
  installer.
- Every piece of software (toolchains, SDKs, CLIs, runtimes) MUST be installed on
  the E: drive, never on C:. Tools go in their own folder under
  `E:\Applications\<Tool>`; project-local binaries go in `tools/` (gitignored).
  If an installer forces files onto C:, say so in your report.
- Cargo build output never goes on C:. Before any cargo command set
  `CARGO_TARGET_DIR=E:\Applications\CargoTarget\camdeck\<your-worktree-name>`
  (one folder per worktree so parallel builds do not block each other).
- Never print, log, commit or copy secrets: camera verification codes, cloud
  passwords, tokens, appKeys. Tests use fake credentials only. Real credentials
  come from the user secret store at runtime (Windows Credential Manager / DPAPI).
- The source is public (owner, 2026-12-04; ADR-0044). The owner allows
  (2026-11-23/24) private, unofficial vendor cloud APIs and reverse engineering
  of vendor protocols and of the DLLs installed in `E:\Applications\Ezviz Studio`
  for interoperability with the owner's own devices (the EZVIZ bridge and
  `ezviz-cas` stream in pure Rust over VTM/VTDU without loading vendor DLLs;
  only the standalone `ezviz-cas selftest` RE cross-check still loads
  `libCASClient.dll` in place at low integrity — see
  `docs/recon/ezviz-netstream-re.md`). Never commit, copy or redistribute vendor
  files, binaries, keys or extracted secrets; recon notes must not contain
  secrets. Never run EzvizStudio.exe, its updater or installer, never let vendor
  DLLs write into their folder, never log in to the owner's real accounts or
  move a real camera without asking. Reverse engineering is a normal, allowed
  tool here: static and dynamic analysis of vendor binaries (Ghidra, rizin,
  debuggers), capturing and decoding the traffic of the owner's own devices and
  apps, and re-implementing vendor protocols. Do not stop at "undocumented"; dig
  in, and record findings in `docs/recon/`.
- Mobile apps are sideload only (owner, 2026-12-05): debug APK, unsigned or
  free-Apple-ID .ipa. Any app-store submission needs the owner's explicit
  approval after legal review. Every desktop push, tag or release needs fresh
  owner approval.
- Code, identifiers, commit messages, docs: English. Talk to the owner in
  Vietnamese.
- Smallest complete change. No speculative abstractions beyond the provider
  seams defined in `docs/architecture.md`.
- Every behaviour change ships with tests (unit + integration where an I/O
  boundary is crossed). Run the full test suite before reporting done and paste
  the summary line.
- Conventional commits (`feat:`, `fix:`, `test:`, `docs:`, `chore:`).

## Where things are
- `docs/recon/` — findings about the original app and the camera protocols.
- `docs/architecture.md` — module boundaries and provider contracts.
- `docs/superpowers/specs/` — design docs; `docs/superpowers/plans/` — plans.
- `src/` — production code; `tests/` — unit and integration tests.

## Finding code fast (graphify)
A code knowledge graph lives in `graphify-out/graph.json` in the main checkout
`E:/lethu/LETU/projects/apps/camdeck` (gitignored, about 15k nodes). Query it before
reading files by hand; it saves tokens and points straight at the right file and line:
- `graphify query "<question>" --budget 800` — run from that folder (worktrees pass
  `--graph E:/lethu/LETU/projects/apps/camdeck/graphify-out/graph.json`).
- `graphify explain "<Symbol>"`, `graphify path "<A>" "<B>"` — one node, or how two connect.
- The graph can lag behind the branch; always confirm a hit in the file itself.
- Refresh after large merges: `graphify update .` (code only, no LLM).
