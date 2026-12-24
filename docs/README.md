# Peeper documentation

Peeper is a lightweight Windows client that shows and controls cameras of every brand in
one grid. The app was called CamDeck; the crates, the `CAMDECK_HOME` variable, the
credential keys and the repo keep that name.

This page lists every document and says what it is for. Start with the row that matches
what you want to do.

## Using Peeper

| Document | What it covers |
|----------|----------------|
| [Peeper and AI agents (MCP)](mcp.md) | Letting Claude Code, Codex, Claude Desktop, Cursor or Gemini CLI use Peeper over a local port: the two switches, the token, the tools, copy-paste setup. |
| [User guide](user-guide.md) | Adding cameras, EZVIZ and Imou sign-in, the grid, PTZ, presets, playback, recording, clips, notifications, quick controls, the device sheet, gamepad, settings, where data lives, and troubleshooting. |
| [Feature status](features.md) | Which features are released, on `main` only or missing, on Windows and in the phone apps, and which ones you can turn off. |
| [Release and installer](release.md) | Building the MSI, installing, upgrading and uninstalling. |

## Building and changing Peeper

| Document | What it covers |
|----------|----------------|
| [Development guide](development.md) | Prerequisites, `scripts\env.ps1`, build and run, `scripts\check.ps1`, testing rules, crate layout, commit conventions. |
| [Vision](vision.md) | Product goals, non-goals and measurable targets. |
| [Process](process.md) | Branch per task, the test pyramid, the review loop, CI gates, release steps and the Definition of Done. |
| [Critical features](CRITICAL.md) | The features the product is judged by, each with one acceptance sentence that must pass on real devices, and the two-strike rule for reopened bugs. |
| [Threat model](security/threat-model.md) | Assets, trust boundaries, threats, mitigations and open security gaps. |
| [Legal review needed](legal/review-needed.md) | Open legal questions for the owner and a lawyer. |
| [Sync service setup](sync-setup.md) | Owner guide: the Supabase project, Google sign-in, the GitHub repository variables, a dev setup and a live-check list. |
| [Tooling inventory](tooling.md) | Every tool the build, checks, installer and CI use: version, location, official source, purpose. |
| [Architecture](architecture.md) | Module boundaries, provider contracts and data flow. Parts of its crate table predate the Peeper rename and the Imou bridge; the workspace `Cargo.toml` files are authoritative. |
| [Bridge protocol](bridge-protocol.md) | The `camdeck-bridge/1` wire protocol (JSON-RPC 2.0 over stdio), capabilities, errors and the conformance checks. |
| [Adding a bridge](bridges/new-bridge.md) | How to add a new camera brand as an out-of-process bridge. |
| [Decision records](adr/) | One file per decision (ADR-0001 to ADR-0088; 0087 is reserved). Read the ADR before changing the area it covers. |

## Research and design history

| Folder | What it covers |
|--------|----------------|
| [recon/](recon/) | Findings about EZVIZ Studio and the EZVIZ, Imou and Dahua protocols. |
| [design/](design/) | Brand, UI layout and UI redesign notes, dialog copy. |
| [diagrams/](diagrams/) | HTML diagrams of the system, login, PTZ routing, tile lifecycle, live data flow, playback, recording, audio, alarms and talk. |
| [superpowers/specs/](superpowers/specs/) and [superpowers/plans/](superpowers/plans/) | Design documents and implementation plans. |
| [spikes/](spikes/) | RAM and network-stream experiments that informed the decode and render path. |
| [reviews/](reviews/) | Design, plan and code reviews. |
| [refactor/](refactor/) | Refactoring plans and follow-ups. |
| [bridges/](bridges/) | Bridge authoring notes. |

## Project policy files (repository root)

| Document | What it covers |
|----------|----------------|
| [README](../README.md) | What Peeper is, quick start, repository map. |
| [CONTRIBUTING](../CONTRIBUTING.md) | Workflow, commit style, checks before merge. |
| [SECURITY](../SECURITY.md) | How secrets are stored and handled, and how to report a problem. |
| [PRIVACY](../PRIVACY.md) | What Peeper stores, what it sends and to whom, and how to delete it. |
| [DISCLAIMER](../DISCLAIMER.md) | Not affiliated with vendors, trademarks, no warranty, the user's duties. |
| [CODE_OF_CONDUCT](../CODE_OF_CONDUCT.md) | Contributor Covenant 2.1 and how to report a problem. |
| [CHANGELOG](../CHANGELOG.md) | Release history. |
| [AGENTS](../AGENTS.md) | The rules every human and AI agent working on the repo must follow. |
| [THIRD_PARTY_NOTICES](../THIRD_PARTY_NOTICES.md) | Licences of bundled and linked third-party software. |
| [LICENSE-MIT](../LICENSE-MIT), [LICENSE-APACHE](../LICENSE-APACHE) | Peeper's own licence: `MIT OR Apache-2.0`, use either. |
