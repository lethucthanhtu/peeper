# CamDeck Architecture Untangling & Refactoring Plan (v2)

**Status:** APPROVED FOR PLANNING (Step 1 pre-approved by owner; zero code changes this round)  
**Date:** 2026-11-24  
**Author:** Antigravity (Advanced Agentic Pair Programmer)  
**Target Repository:** `camdeck`  
**Working Branch:** `v2-untangle-plan`  
**Methodology:** `untangle-codebase` & `graphify`

---

## 1. Executive Summary & Graphify Analysis

CamDeck has completed its V1 functional milestone: the system compiles cleanly under Rust 2024 edition, enforces `#![deny(unsafe_code)]`, passes all 488 tests in `check.ps1` with zero clippy warnings, runs on DirectX 11 hardware decoding with software fallback, and respects the strict multi-drive constraints (E: drive tooling, zero writes to `Ezviz Studio`, secret redacting).

However, rapid vertical feature delivery has concentrated substantial architectural complexity into a handful of "god files" and created hidden coupling across layer boundaries.

### Graphify Knowledge Graph Metrics
Analysis of the persistent knowledge graph (`E:/lethu/LETU/projects/camdeck/graphify-out/graph.json` and `GRAPH_REPORT.md`) reveals:
- **Total Graph Scale:** 5,730 nodes, 12,661 edges, 264 communities.
- **Top God / Concentrator Nodes by Degree:**
  - `DeviceId` (degree 171) & `StreamId` (degree 98) in `camdeck-core`
  - `Msg` (degree 142) & `AppState` (degree 124) in `camdeck-app`
  - `ApiError` (degree 131) in `camdeck-bridge-ezviz`
  - `LanDevice` (degree 118) in `camdeck-lan`
  - `Runner` / `Session` (degree 109) in `camdeck-media`
  - `Runtime` (degree 104) in `camdeck-app/src/wiring.rs`
- **Top Concentrator Files by Node Count:**
  1. `src/camdeck-app/src/wiring.rs`: **132 nodes, 104 direct connections, 1,924 lines** (largest composition monolith in the repo)
  2. `src/camdeck-bridge/src/proto/methods.rs`: 119 nodes (protocol schema definitions)
  3. `src/camdeck-media/src/session.rs`: 119 nodes, 1,450 lines (tile state machine & retry backoff)
  4. `src/camdeck-bridge/src/host/supervisor.rs`: 107 nodes, 1,232 lines (bridge process supervision & restart backoff)
  5. `src/camdeck-app/src/state.rs`: 92 nodes, 562 lines (UI reducer & effects)

### Objective
This document outlines an ordered, risk-mitigated refactoring plan to eliminate code smells across five primary dimensions (**Hidden Links**, **Needless Links**, **Surplus**, **Special Cases**, **Inconsistent Abstractions**), plus two expanded areas pre-approved by the owner (**Restating Comments** and **Fragile/Low-Value Tests**).

---

## 2. Decision Log (Architecture Decision Records)

### ADR-U01: Decomposition of God Module `wiring.rs` into Submodules
- **Context:** `src/camdeck-app/src/wiring.rs` is 1,924 lines long with 104 connections. It couples six unrelated concerns: LAN configuration projection, cloud device caching, PTZ routing/pinning, bridge account storage persistence, tile lifecycle/stream openers, and effect dispatch (`apply`).
- **Options Considered:**
  1. *In-place cleanup:* Keep a single 1,500+ line file and clean up inner functions. (Rejected: fails to establish clear module boundaries or allow isolated testing).
  2. *Push logic to core/lan:* Move serial matching and PTZ fallback into `camdeck-core` or `camdeck-lan`. (Rejected: violates dependency inversion; `camdeck-lan` must not know about cloud bridge candidate devices).
  3. *Decompose into `camdeck-app::composition`:* Split `wiring.rs` into a cohesive module directory `src/camdeck-app/src/composition/` (or `wiring/`) with dedicated submodules: `ptz_routing.rs`, `cloud.rs`, `tiles.rs`, `bridge_accounts.rs`, `runtime.rs`, and `mod.rs`.
- **Decision:** Option 3.
- **Rationale:** Preserves the approved architectural boundary (`camdeck-app` as composition root) while breaking the 1,924-line monolith into single-responsibility units (<350 lines each).
- **Consequences:** Reduces cognitive load, isolates unit tests (PTZ pinning vs. serial matching vs. tile management), and eliminates file contention.

---

### ADR-U02: Elimination of Global `CONFIG_WRITE` Mutex via Synchronized `ConfigStore`
- **Context:** `wiring.rs` declares `static CONFIG_WRITE: Mutex<()> = Mutex::new(());` (line 64). Both `apply(Effect::SaveConfig)` and `ConfigAccounts::modify` coordinate through this global static lock to avoid corrupting `config.toml`.
- **Options Considered:**
  1. *Retain static Mutex:* Keep `CONFIG_WRITE`. (Rejected: hidden global state; invisible in type signatures; prevents multi-store tests).
  2. *Pass explicit Mutex handle:* Wrap `ConfigStore` in an external `Arc<Mutex<ConfigStore>>`. (Rejected: leaks concurrency coordination to all callers).
  3. *Internal Synchronization in `ConfigStore`:* Add internal read-write / transaction locks inside `ConfigStore` with a helper `modify_config<F>(&self, f: F) -> Result<(), SaveError>`.
- **Decision:** Option 3.
- **Rationale:** Encapsulates persistence concurrency inside `camdeck-config`. Callers simply invoke atomic modification methods.
- **Consequences:** `ConfigAccounts` can move into `camdeck-config`, removing 70 lines of bridge persistence boilerplate from the app crate and eliminating a hidden global link.

---

### ADR-U03: Elimination of Egui Temp Memory Injection in Dialogs (Gated on Worker)
- **Context:** `app.rs` calls `install_dialogs(ctx, rt, discovery)` which injects 4 separate service bundles into `egui::Context::data_mut` using untyped temporary memory keys (`camdeck.settings.services`, etc.). Dialogs fetch them dynamically; if missing or evicted, they render "Chưa sẵn sàng".
- **Options Considered:**
  1. *Retain temp memory:* Status quo. (Rejected: untyped dynamic casting, temporal ordering requirement, brittle dialog testing).
  2. *Pass explicit `DialogServices` in `show()`:* Pass an explicit, strongly typed context struct to dialog renderers.
- **Decision:** Option 2, **gated behind Phase 4** (must hold until the active UI worker on `src/camdeck-app/src/ui/` finishes and merges).
- **Rationale:** Prevents merge conflicts with concurrent UI development while completely eliminating the hidden temporal link between `install_dialogs` and UI drawing.
- **Consequences:** Dialog dependencies become compile-time verified; eliminates `ctx.data_mut` casts.

---

### ADR-U04: Test Suite Acceleration via Injectable Timing Knobs
- **Context:** Nextest takes ~17.1 seconds for 488 tests. Single tests like `tests/media_session.rs::hidden_pauses_after_10s` take 12.2 seconds because they use real `tokio::time::sleep(Duration::from_secs(9))` waiting for hardcoded constants (`HIDDEN_PAUSE = 10s`).
- **Options Considered:**
  1. *Virtual time for everything (`start_paused = true`):* (Rejected: MediaMTX and local network sockets run in real time; paused tokio clocks freeze socket I/O).
  2. *Injectable `SessionTuning`:* Introduce a tuning struct (similar to `SupervisorTuning`) allowing tests to override `hidden_pause` (e.g. 100ms instead of 10s) and `stall` intervals.
- **Decision:** Option 2.
- **Rationale:** Enables integration tests to exercise complete state transitions end-to-end without idling for 9–10 seconds.
- **Consequences:** Drops total integration test suite execution time from 17.1s to <5.0s without sacrificing fidelity.

---

### ADR-U05: Cleaning Echoing Comments & Deduplicating Test Harness
- **Context:** Over 100 comments merely repeat identifier names or restate obvious code statements. Furthermore, 12 integration test binaries each replicate identical copies of `support::mediamtx::sha256_known_vector` and `support::smoke::support_finds_no_tool_named_nonexistent`.
- **Options Considered:**
  1. *Leave as-is:* (Rejected: adds noise, bloats build times, produces duplicate test outputs).
  2. *Purge restating comments and consolidate smoke checks:* Remove trivial echoing doc comments and inline notes; run support harness checks once in a dedicated `tests/harness_smoke.rs`.
- **Decision:** Option 2.
- **Rationale:** Aligns with standard Rust idiomatic code guidelines and keeps the test summary informative.

---

## 3. Catalogue of Tangled Structures & Code Smells

### 3.1 God Modules & Concentrators

| ID | Location | Size / Metrics | Description & Impact |
|:---|:---|:---|:---|
| **GM-01** | `src/camdeck-app/src/wiring.rs` | 1,924 lines, 104 graph edges, 132 nodes | **Composition Monolith:** Couples LAN config conversion, serial matching, PTZ route calculation & stateful device pinning, cloud device cache syncing, bridge accounts persistence (`BridgeAccountStore`), stream opener adapters (`LazyOpener`, `EphemeralOpener`), tile collection tracking (`Tiles`), runtime lifecycle (`Runtime`), and effect execution (`apply`). |
| **GM-02** | `src/camdeck-bridge/src/host/supervisor.rs` | 1,232 lines, 107 nodes | **Process Supervision Monolith:** Combines process spawning (`JobSpawner`), JSON-RPC client management, protocol handshake, account credential replay loop, ping heartbeat ticker, stderr sink teeing with line-length/daily-cap truncation and secret redaction, and backoff crash counting. |
| **GM-03** | `src/camdeck-media/src/session.rs` | 1,450 lines, 119 nodes | **State Machine & Test Monolith:** 485 lines of core state machine logic coupled with 965 lines of inline transition tests, hardcoded time constants (`HIDDEN_PAUSE`, `STALL`, `HEALTHY_RESET`), and dual-path refresh accounting. |

---

### 3.2 Hidden Links (Implicit Connections, Temporal Coupling, Global State)

| ID | Locations | Mechanism | Problem & Risk |
|:---|:---|:---|:---|
| **HL-01** | `wiring.rs:64` | `static CONFIG_WRITE: Mutex<()> = Mutex::new(());` | Global static mutex used to coordinate read-modify-write cycles of `config.toml` between UI effects (`Effect::SaveConfig`) and background bridge account updates (`ConfigAccounts`). Invisible in function signatures and breaks isolation. |
| **HL-02** | `app.rs:26-59`, `ui/settings.rs`, `ui/add_camera.rs`, `ui/bridges.rs`, `ui/import.rs` | `ctx.data_mut(\|d\| d.insert_temp(...))` | Egui untyped temporary memory bag used for dependency injection. If dialogs are rendered before `install_dialogs` or if egui evicts temp data, dialogs fail silently with fallback text "Chưa sẵn sàng". |
| **HL-03** | `wiring.rs:282-300` | `pin_ptz(&mut pinned, id, cmd, fresh)` | Stateful PTZ device pinning: a `Move` command pins the target device in `Tiles::ptz_pinned`, and only a subsequent `Stop` releases it. If a `Stop` is dropped, lost, or cancelled, subsequent moves remain pinned to a stale device indefinitely. |
| **HL-04** | `app.rs:69-75`, `app.rs:118-135` | `enum Phase { Skeleton, TilesStarted, Running }` | Temporal startup coupling spread across frame counters: frame 0 renders skeleton, frame 1 spawns tile runners, frame 2 starts bridge child processes. Fragile ordering dependent on egui paint ticks. |
| **HL-05** | `wiring.rs:847-866`, `wiring.rs:1228-1247` | `refresh_cloud_presets`, `probe_lan` | Asynchronous probe race: presets are loaded on `TileLive`, but ONVIF probe finishes later. Requires secondary preset fetching and event re-emission (`Msg::PresetsLoaded`), plus re-fetching whenever cloud device versions bump. |

---

### 3.3 Needless Links (Leaky Abstractions, Inverted/Misplaced Dependencies)

| ID | Locations | Entangled Components | Problem & Solution |
|:---|:---|:---|:---|
| **NL-01** | `wiring.rs:302-367` | `camdeck-app` & `camdeck-bridge::host::provider::BridgeAccountStore` | The app composition root directly implements a bridge persistence trait (`ConfigAccounts`) by wrapping `ConfigStore`. Should live in `camdeck-config` as a first-class feature. |
| **NL-02** | `wiring.rs:22-24`, `wiring.rs:1387-1424` | `camdeck-app` & `camdeck-bridge::proto::methods` | `wiring.rs` imports low-level protocol envelope types (`LoginStartParams`, `LoginStep`, `LoginSubmitParams`, `LoginValue`, `SecretValue`, `FieldKind`). Leaks bridge JSON-RPC protocol wire shapes into the app composition root. |
| **NL-03** | `wiring.rs:377-531` | `wiring.rs` & `camdeck-core::traits::SourceOpener` | Ad-hoc opener hierarchy (`DeviceOpener`, `LazyOpener`, `EphemeralOpener`, `DeviceSnapshot`) implemented inside `wiring.rs` rather than in a dedicated media/tile adapter module. |
| **NL-04** | `wiring.rs:777-780`, `wiring.rs:954-972` | `Runtime` & `camdeck-media` | `Runtime` directly manages `gpu: Option<Arc<DeviceManager>>`, `env_cpu: bool`, `ffmpeg_ok: bool`, and runtime context entry for D3D11 factory creation, exposing media engine internals to app state. |

---

### 3.4 Surplus & Dead Machinery

| ID | Locations | Entity | Nature of Surplus |
|:---|:---|:---|:---|
| **SD-01** | `camdeck-app/src/state.rs:21` | `pub type PresetToken = PresetId;` | Unused type alias that introduces dual terminology (`PresetToken` vs `PresetId`) across app and core. |
| **SD-02** | `wiring.rs:66`, `provider.rs:17`, `add_camera.rs:15`, `settings.rs:13` | `fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T>` | Duplicated verbatim mutex poisoning recovery helper replicated across 5+ files instead of a single utility. |
| **SD-03** | `wiring.rs:76`, `provider.rs:67`, `core/ids.rs` | String prefix checks (`c.provider.as_str() == "lan"`, `strip_prefix("lan:")`) | Ad-hoc string prefix slicing repeated throughout provider and wiring modules instead of using strongly typed enum dispatch on `ProviderId`. |
| **SD-04** | `wiring.rs:306-311`, `wiring.rs:1468-1471` | Nested error wrappers | Redundant double error mapping (`map_err(..).map_err(..)`), creating unreachable or redundant `Error::Internal` variants. |

---

### 3.5 Special Cases & Inconsistent Abstractions

| ID | Locations | Inconsistency | Description & Resolution |
|:---|:---|:---|:---|
| **SC-01** | `wiring.rs:408-454`, `wiring.rs:875-879` | LAN vs. Bridge Device Lifecycle | LAN devices are eagerly instantiated and loaded into `LanProvider` at startup, whereas Bridge devices are lazy and resolved on first frame. Normalized by treating all providers through uniform provider registries. |
| **SC-02** | `wiring.rs:105-123` | Hardcoded Vendor Suffix Matching | `serials_match` has special-case logic for Hikvision/EZVIZ serial tails (`MIN_SERIAL_TAIL = 8`) hardcoded inside the generic composition root. Should be factored into a dedicated identifier correlation helper. |
| **SC-03** | `wiring.rs:484-513`, `wiring.rs:1315-1325` | Ephemeral Password Interception | `EphemeralOpener` mutates `SourceDescriptor::Rtsp` to inject `AuthSecret::Ephemeral`, carving out an out-of-band path that bypasses the normal `SecretStore` lookup. |
| **SC-04** | `wiring.rs:515-530`, `camdeck-media/src/runner.rs` | Dual Snapshot Path | High-resolution hardware snapshots attempt `Device::snapshot()`, but fall back to runner decoded frame snapshots. The routing logic is split between `wiring.rs` and `runner.rs`. |

---

### 3.6 Comments (Restating Code)

*Owner Pre-Approved: Strip trivial comments that echo identifier names or immediate syntax.*

| ID | Locations | Sample Restating Comment | Recommended Action |
|:---|:---|:---|:---|
| **CR-01** | `camdeck-app/src/ui/settings.rs:24-27` | `/// The folder is on the system drive (C:).`<br>`/// The path is not absolute.` | Remove doc comments that merely echo `DirRejected::SystemDrive` and `DirRejected::NotAbsolute`. |
| **CR-02** | `camdeck-app/src/state.rs:20` | `/// A PTZ preset token; core calls it PresetId.` | Remove comment along with redundant type alias. |
| **CR-03** | `camdeck-media/src/session.rs:12,14,20` | `/// No frame for this long while Live (or Opening) is a stall.`<br>`/// A tile hidden for this long is paused and its stream closed.` | Shorten or inline into constant definitions. |
| **CR-04** | `camdeck-media/src/session.rs:881,896,949` | `// Jitter is ±20 %.`<br>`// Reopen and play for 61 s.`<br>`// The next failure starts again at 1 s.` | Remove narrative inline comments echoing the test assertions directly below them. |
| **CR-05** | `camdeck-bridge-ezviz/tests/rpc_flow.rs:223,227` | `// The same loginId still works with the right password.`<br>`// A finished sign-in is gone.` | Delete inline comments that duplicate test assertion intent. |

---

### 3.7 Fragile & Low-Value Tests

*Owner Pre-Approved: Accelerate test runs and remove fragile wall-clock sleeps.*

| ID | Test Binary / Function | Flaw | Remedy |
|:---|:---|:---|:---|
| **TF-01** | `tests/media_session.rs::hidden_pauses_after_10s` | **12.2s wall-clock duration:** Uses `tokio::time::sleep(Duration::from_secs(9)).await` waiting for hardcoded 10s constant `HIDDEN_PAUSE`. | Add `SessionTuning` to `Machine` / `TileRunner` with default 10s, allowing test to inject a 100ms pause and complete in <200ms. |
| **TF-02** | `tests/bridge_supervisor.rs::slow_ping_during_login_not_killed` | **4.7s wall-clock duration:** Relies on real-time sleep intervals and ping ticks. | Tune ping intervals down to 50ms in test tuning parameters. |
| **TF-03** | 12 integration test binaries (`tests/*.rs`) | **Duplicate execution:** Every integration test binary redundantly compiles and runs `support::mediamtx::sha256_known_vector` and `support::smoke::support_finds_no_tool_named_nonexistent`. | Consolidate into a single `tests/support_harness.rs` binary, removing 24 redundant test executions from nextest. |

---

## 4. Active Worker Boundaries & Concurrency Gates

To prevent merge conflicts with active sibling workers, the refactoring plan enforces strict file isolation boundaries:

```
┌────────────────────────────────────────────────────────────────────────┐
│ ACTIVE CONCURRENT WORKER RESERVATIONS (READ-ONLY FOR THIS PLAN)        │
│ 1. src/camdeck-app/src/ui/**           (Worker 1: Dialog UI polish)    │
│ 2. src/camdeck-bridge-ezviz/**         (Worker 2: Ezviz auth/cloud)    │
│ 3. helpers/ezviz-cas/**                (Worker 2: Ezviz CAS helper)    │
└────────────────────────────────────────────────────────────────────────┘
                                 │
                                 ▼
┌────────────────────────────────────────────────────────────────────────┐
│ SAFE ZONES (IMMEDIATE REFACTORING PHASES 1–3)                          │
│ • src/camdeck-config/**                • src/camdeck-lan/**            │
│ • src/camdeck-core/**                  • src/camdeck-media/**          │
│ • src/camdeck-app/src/wiring/**        • tests/**                      │
└────────────────────────────────────────────────────────────────────────┘
```

**Rule:** Any step labeled `[CONCURRENCY GATE: UI Worker]` or `[CONCURRENCY GATE: Ezviz Worker]` must NOT be merged or executed until the respective worker's branch has landed on `main`.

---

## 5. Phased Refactoring Execution Plan

```mermaid
flowchart TD
    subgraph Phase 1: Core & Config Foundation
        P1_1[1.1 Move ConfigAccounts to camdeck-config & Remove CONFIG_WRITE]
        P1_2[1.2 Remove Surplus Types & Deduplicate lock helper]
        P1_3[1.3 Clean Restating Comments in Core & Config]
    end

    subgraph Phase 2: Media Test Suite Acceleration
        P2_1[2.1 Add SessionTuning & Eliminate 9s Sleep in media_session]
        P2_2[2.2 Deduplicate Test Harness Smoke Checks]
    end

    subgraph Phase 3: Composition Monolith Decomposition
        P3_1[3.1 Extract composition/ptz_routing.rs]
        P3_2[3.2 Extract composition/cloud.rs]
        P3_3[3.3 Extract composition/tiles.rs]
        P3_4[3.4 Extract composition/runtime.rs]
        P3_5[3.5 Assemble composition/mod.rs & apply]
    end

    subgraph Phase 4: UI Decoupling Gated
        P4_1[4.1 Replace Egui Temp Memory with Typed DialogContext]
        P4_2[4.2 Replace add_camera Memory temp store]
    end

    subgraph Phase 5: Bridge Protocol Facade Gated
        P5_1[5.1 Add High-Level Auth Facade to BridgeProvider]
    end

    P1_1 --> P1_2 --> P1_3
    P1_3 --> P2_1 --> P2_2
    P2_2 --> P3_1 --> P3_2 --> P3_3 --> P3_4 --> P3_5
    P3_5 -.->|Hold for UI Worker Merge| P4_1 --> P4_2
    P3_5 -.->|Hold for Ezviz Worker Merge| P5_1
```

---

### Phase 1: Core Foundation & Store Concurrency (Safe Zone)
*Target: Remove global mutex `CONFIG_WRITE`, migrate `ConfigAccounts` to `camdeck-config`, clean surplus types.*

#### Step 1.1: Move `ConfigAccounts` to `camdeck-config` and Eliminate Global `CONFIG_WRITE` Mutex
- **Goal:** Solve **HL-01** and **NL-01**.
- **Action:**
  1. In `src/camdeck-config/src/store.rs`, add transactional method:
     ```rust
     pub fn modify_config<F>(&self, f: F) -> Result<(), SaveError>
     where F: FnOnce(&mut Config);
     ```
     Guarded by an internal `parking_lot::Mutex<()>` in `ConfigStore`.
  2. Implement `BridgeAccountStore` for `ConfigStore` directly in `camdeck-config` (feature-gated or standard).
  3. In `src/camdeck-app/src/wiring.rs`, remove `static CONFIG_WRITE`, `struct ConfigAccounts`, and point callers to `rt.config`.
- **Blast Radius:** `camdeck-config/src/store.rs`, `camdeck-app/src/wiring.rs`. (Risk: Low).
- **Verification:**
  ```powershell
  cargo test -p camdeck-config
  cargo test -p camdeck-app --test ui_smoke
  ```
- **Rollback:** Revert git commit for step 1.1.

#### Step 1.2: Remove Surplus Types and Deduplicate Mutex Helper
- **Goal:** Solve **SD-01**, **SD-02**, and **SD-03**.
- **Action:**
  1. Remove `pub type PresetToken = PresetId;` from `camdeck-app/src/state.rs`. Replace all references with `PresetId`.
  2. Create `camdeck-core::sync::lock(m: &Mutex<T>) -> MutexGuard<'_, T>` and export it. Remove duplicated `fn lock` definitions across `wiring.rs`, `provider.rs`, etc.
- **Blast Radius:** `camdeck-app/src/state.rs`, `camdeck-core/src/lib.rs`. (Risk: Low).
- **Verification:**
  ```powershell
  cargo check --workspace --all-targets
  ```

#### Step 1.3: Clean Restating Comments in Core & Config Crates
- **Goal:** Solve **CR-01**, **CR-02**, and **CR-03**.
- **Action:** Delete echoing doc comments and narrative inline comments in `camdeck-core`, `camdeck-config`, and `camdeck-lan`.
- **Blast Radius:** Comments only. (Risk: Zero).
- **Verification:** `cargo clippy --workspace --all-targets`

---

### Phase 2: Media Test Suite Acceleration & Session Refactoring (Safe Zone)
*Target: Drop test suite runtime from ~17s to <5s, accelerate developer feedback loop.*

#### Step 2.1: Introduce `SessionTuning` to `camdeck-media::session`
- **Goal:** Solve **TF-01** and **GM-03**.
- **Action:**
  1. Define `SessionTuning` in `camdeck-media/src/session.rs`:
     ```rust
     #[derive(Clone, Copy, Debug)]
     pub struct SessionTuning {
         pub hidden_pause: Duration,
         pub stall: Duration,
         pub healthy_reset: Duration,
         pub refresh_lead: Duration,
         pub refresh_timeout: Duration,
     }
     impl Default for SessionTuning { ... } // Uses 10s, 60s, etc.
     ```
  2. Pass `SessionTuning` to `Machine::new_with_tuning(...)` and `TileRunner::spawn_with_tuning(...)`.
  3. In `tests/media_session.rs::hidden_pauses_after_10s`, configure `hidden_pause: Duration::from_millis(100)` and assert state transitions without sleeping for 9 seconds.
- **Blast Radius:** `camdeck-media/src/session.rs`, `camdeck-media/src/runner.rs`, `tests/media_session.rs`. (Risk: Low).
- **Verification:**
  ```powershell
  cargo test -p camdeck-tests --test media_session hidden_pauses_after_10s
  # Runtime must drop from 12.2s to <0.3s
  ```

#### Step 2.2: Deduplicate Integration Test Support Checks
- **Goal:** Solve **TF-03**.
- **Action:**
  1. Create `tests/support_harness.rs` containing `sha256_known_vector` and `support_finds_no_tool_named_nonexistent`.
  2. Remove those two identical test functions from `tests/bridge_*.rs`, `tests/media_*.rs`, `tests/onvif_*.rs`, `tests/discovery.rs`, `tests/sentinel.rs`, `tests/ui_smoke.rs`.
- **Blast Radius:** `tests/*.rs`. (Risk: Low).
- **Verification:** `cargo test -p camdeck-tests` (verifying 24 fewer redundant test runs).

---

### Phase 3: Composition Monolith Decomposition (`wiring.rs`) (Safe Zone)
*Target: Decompose 1,924-line `wiring.rs` into `camdeck-app/src/composition/` submodules.*

#### Step 3.1: Extract `composition/ptz_routing.rs`
- **Goal:** Solve **SC-02**, **HL-03**, and isolate **GM-01** PTZ logic.
- **Action:**
  1. Create `src/camdeck-app/src/composition/ptz_routing.rs`.
  2. Move:
     - `CloudCandidate`, `serials_match`, `match_cloud_by_serial`
     - `PtzRoute`, `ptz_route`, `pin_ptz`
     - Dedicated unit tests from `wiring.rs:1516-1631`
  3. Add a guard to `pin_ptz` that auto-expires pinned moves after `PTZ_TIMEOUT * 2` if no `Stop` was received, eliminating device leaks (**HL-03**).
- **Blast Radius:** `src/camdeck-app/src/composition/ptz_routing.rs`. (Risk: Low).
- **Verification:** `cargo test -p camdeck-app`

#### Step 3.2: Extract `composition/cloud.rs`
- **Goal:** Isolate cloud device tracking from `wiring.rs`.
- **Action:**
  1. Create `src/camdeck-app/src/composition/cloud.rs`.
  2. Move `CloudDevices`, `DevicesByBridge`, `watch_cloud`.
- **Blast Radius:** `src/camdeck-app/src/composition/cloud.rs`. (Risk: Low).
- **Verification:** `cargo test -p camdeck-app`

#### Step 3.3: Extract `composition/tiles.rs`
- **Goal:** Solve **NL-03**, **SC-03**, and extract tile tracking.
- **Action:**
  1. Create `src/camdeck-app/src/composition/tiles.rs`.
  2. Move:
     - `TileDevice`, `DeviceOpener`, `LazyOpener`, `EphemeralOpener`, `DeviceSnapshot`
     - `Tiles` struct, `ffmpeg_missing_view`
     - `impl TileSource for Tiles`
- **Blast Radius:** `src/camdeck-app/src/composition/tiles.rs`. (Risk: Medium).
- **Verification:** `cargo test -p camdeck-app --test ui_smoke`

#### Step 3.4: Extract `composition/runtime.rs`
- **Goal:** Solve **NL-04** and isolate runtime lifecycle.
- **Action:**
  1. Create `src/camdeck-app/src/composition/runtime.rs`.
  2. Move:
     - `BridgeRt`, `PendingLogin`, `LoginMaps`
     - `Runtime` struct, `Runtime::new`, `Runtime::start_all`, `Runtime::start_bridges`
     - `ensure_gpu`
- **Blast Radius:** `src/camdeck-app/src/composition/runtime.rs`. (Risk: Medium).
- **Verification:** `cargo test -p camdeck-app`

#### Step 3.5: Assemble `composition/mod.rs` & Re-export as `wiring`
- **Goal:** Complete **GM-01** decomposition.
- **Action:**
  1. Create `src/camdeck-app/src/composition/mod.rs` containing `apply`, `save_config`, `probe_lan`, `ptz`, `snapshot`.
  2. In `src/camdeck-app/src/lib.rs`, export `pub mod wiring { pub use crate::composition::*; }` for backwards compatibility with `main.rs`, `app.rs`, and tests.
- **Blast Radius:** `src/camdeck-app/src/wiring.rs` (deleted / replaced by modular folder). (Risk: Medium).
- **Verification:**
  ```powershell
  .\scripts\check.ps1
  ```

---

### Phase 4: UI Service Decoupling & Clean Inversion [CONCURRENCY GATED]
*Prerequisite: Wait until active worker on `src/camdeck-app/src/ui/` finishes and merges.*

#### Step 4.1: Eliminate Egui Temp Memory Service Injection (`install_dialogs`)
- **Goal:** Solve **HL-02**.
- **Action:**
  1. Define `pub struct DialogContext<'a>` in `camdeck-app/src/ui/mod.rs` holding references to `data_dir`, `store`, `discovery`, `runtime_handle`, `bridge_states`.
  2. Pass `&DialogContext` directly to `settings::show`, `add_camera::show`, `bridges::show`, `import::show`.
  3. Remove `install_dialogs`, `settings::install`, `add_camera::install`, etc.
- **Blast Radius:** `src/camdeck-app/src/app.rs`, `src/camdeck-app/src/ui/*.rs`. (Risk: High).
- **Verification:**
  ```powershell
  cargo test -p camdeck-app
  cargo test -p camdeck-tests --test ui_smoke
  ```

#### Step 4.2: Replace `add_camera::Memory` Temp Store with Typed State
- **Goal:** Ensure component state is strictly held in typed structs rather than `ctx.data_mut`.
- **Action:** Store dialog-local transient buffers (such as form inputs) in `AppState::dialogs` or in a dedicated view-model struct owned by `CamDeckApp`.
- **Blast Radius:** `src/camdeck-app/src/ui/add_camera.rs`. (Risk: Medium).
- **Verification:** `cargo test -p camdeck-tests --test ui_smoke`

---

### Phase 5: Bridge Protocol Domain Facade [CONCURRENCY GATED]
*Prerequisite: Wait until active worker on `src/camdeck-bridge-ezviz` finishes and merges.*

#### Step 5.1: High-Level Authentication & Account Domain API on `BridgeProvider`
- **Goal:** Solve **NL-02**.
- **Action:**
  1. Refactor `BridgeProvider` to wrap JSON-RPC login calls (`login_start`, `login_submit`, `login_cancel`) in clean, high-level domain methods returning app-level types instead of leaking `camdeck-bridge::proto::methods` structures.
  2. Eliminate direct protocol imports from `camdeck-app`.
- **Blast Radius:** `src/camdeck-bridge/src/host/provider.rs`, `src/camdeck-app/src/composition/runtime.rs`. (Risk: Medium).
- **Verification:**
  ```powershell
  cargo test -p camdeck-bridge
  cargo test -p camdeck-tests --test bridge_provider
  ```

---

## 6. Verification Commands & Blast Radius Matrix

| Step | Target Files | Primary Risk | Verification Command | Gate Status |
|:---|:---|:---:|:---|:---:|
| **1.1** | `config/store.rs`, `wiring.rs` | Concurrency race | `cargo test -p camdeck-config && cargo test -p camdeck-tests --test ui_smoke` | **Safe** |
| **1.2** | `state.rs`, `core/sync.rs` | Compilation breakage | `cargo check --workspace --all-targets` | **Safe** |
| **1.3** | Comments across crates | Formatting / docs | `cargo clippy --workspace --all-targets` | **Safe** |
| **2.1** | `media/session.rs`, `tests/media_session.rs` | Timing regression | `cargo test -p camdeck-tests --test media_session` | **Safe** |
| **2.2** | `tests/*.rs` | Test harness missing | `cargo test -p camdeck-tests` | **Safe** |
| **3.1** | `composition/ptz_routing.rs` | PTZ move drop | `cargo test -p camdeck-app -- ptz` | **Safe** |
| **3.2** | `composition/cloud.rs` | Device list race | `cargo test -p camdeck-app` | **Safe** |
| **3.3** | `composition/tiles.rs` | Stream open failure | `cargo test -p camdeck-tests --test media_rtsp` | **Safe** |
| **3.4** | `composition/runtime.rs` | Startup crash | `cargo test -p camdeck-tests --test sentinel` | **Safe** |
| **3.5** | `composition/mod.rs` | Full composition | `powershell -ExecutionPolicy Bypass -File .\scripts\check.ps1` | **Safe** |
| **4.1** | `app.rs`, `ui/*.rs` | Merge conflict | `cargo test -p camdeck-app` | **Gated on UI Worker** |
| **4.2** | `ui/add_camera.rs` | Merge conflict | `cargo test -p camdeck-tests --test ui_smoke` | **Gated on UI Worker** |
| **5.1** | `bridge/provider.rs` | Merge conflict | `cargo test -p camdeck-tests --test bridge_provider` | **Gated on Ezviz Worker** |

---

## 7. Hard Rules Compliance Checklist

- [x] **No source changes this round:** Zero modifications to `src/`, `helpers/`, or `tests/`. Only `docs/refactor/untangle-plan.md` created.
- [x] **Isolated Worktree:** Operating strictly inside `C:\Users\lethu\orca\workspaces\camdeck\v2-untangle-plan`.
- [x] **Drive Constraints:** Cargo target directory set to `E:\Applications\CargoTarget\camdeck\v2-untangle-plan`. No tools or build outputs placed on C:.
- [x] **Vendor Files Intact:** Zero touches to `E:\Applications\Ezviz Studio` or `E:\Applications\Craft Anything`.
- [x] **Zero Secrets:** No credentials, tokens, or verification codes printed or stored in docs.
- [x] **Git Workflow:** Committing only to `v2-untangle-plan` without pushing or touching `main`.
