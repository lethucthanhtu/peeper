# CamDeck design review — opencode

Reviewer: opencode (dispatched worker), read-only design review as the builder who
would implement this. Scope: `docs/superpowers/specs/2026-11-22-camdeck-design.md`,
`docs/architecture.md`, `docs/bridge-protocol.md`, `docs/adr/0001–0010`, and the
recon they cite. No design files were changed.

---

## 1. Could I write an implementation plan from these docs without asking the owner?

Mostly yes. The ADRs and `architecture.md` are unusually complete for a v1 design:
every crate, trait, thread, error code and test layer is specified, and each
decision cites recon. The open questions below are what I would still have to
resolve or ask about before writing task-by-task work orders.

### (a) Already answered in the docs — just cite them in the plan

| Question | Where it's answered |
|---|---|
| Language/toolchain, install locations | ADR-0001, AGENTS.md |
| RTSP client and transport (TCP, no UDP) | ADR-0004, `[rust-stack "RTSP"]` |
| Decode/render path, spike gate S1 | ADR-0005, `[rust-stack "Decode…", "What to measure first"]` |
| Discovery protocol | ADR-0006 |
| Secret storage, `CredentialRef` shape | ADR-0007 |
| Config file format/location | ADR-0008 |
| Test tooling and layers | ADR-0009 |
| Bridge process isolation mechanics | ADR-0010 |
| Crate boundaries, allowed deps, dep-direction rules | `architecture.md` §2 |
| Capability trait model (`Provider`/`Device`/`Ptz`/… ) | `architecture.md` §3 |
| Media pipeline threads, back-pressure, main/sub switching, reconnect backoff | `architecture.md` §4 |
| Bridge wire format, lifecycle, errors, conformance checks | `bridge-protocol.md` |
| EZVIZ/Imou RTSP URL templates, quirks, credentials | `ezviz-protocols.md` §1.1–1.3, `imou-protocols.md` §1, `architecture.md` §6.1 |
| What must never be built (RE, vendor DLLs, SADP/DHDiscover) | AGENTS.md, design spec §3–4 |

### (b) Minor — a sensible builder decides; my proposed decision

| Question | Proposed decision |
|---|---|
| egui widget layout, icons, keyboard shortcuts | Already explicitly deferred to builders (design spec §10). Ship a plain grid + settings panel first; iterate after the owner sees it. |
| WS-Discovery: which NIC(s) to send Probes on | Send on every non-loopback, non-link-local-only interface; de-duplicate replies by `XAddr`. |
| Exact retina session options per quirk flag | Default to "lenient SDP" for the `ezviz-h8c` preset (per recon), plain/strict for `generic`; adjust after the owner's on-device check (§11.7). |
| Installer technology | Portable zip for v1, as the spec already allows (§10). No MSI, no code signing yet (owner decision #5 stays open). |
| Single-instance enforcement (named mutex name, second-launch behaviour) | A fixed mutex name (`Global\CamDeck-SingleInstance`); second launch brings the existing window to the foreground instead of erroring. |
| Editing an existing camera vs. remove-and-re-add | v1 scope (§6.1) only lists "add" and never says "edit". Propose: allow editing non-secret fields (name, host, ports, preset) in place; require secret re-entry only if the user also changes it. This is a reversible, small call — flagging it so it is a conscious decision, not an accidental gap. |
| Config/layout schema version bump policy | `version = 1` exists but no migration rule is written. Propose: write the migration dispatcher now (`match version { 1 => …, other => Err(Unsupported) }`) even though v1 only has one branch, so a v2 config format is additive, not a rewrite. |
| CamDeck's own project license | Not stated anywhere (only dependency licenses are discussed, ADR-0001/§9, rust-stack "License notes"). For a private, not-distributed v1 this doesn't block anything; flag it for the owner only if/when the app is ever shared outside the owner's PC. |

### (c) Needs the owner — already correctly identified in the docs

Design spec §11 lists these, and I agree they are genuinely owner-only (ToS, money,
irreversible choices): cloud bridges / EZVIZ & Imou Open Platform ToS and cost,
DHDiscover/SADP after v1, go2rtc-style reverse-engineered sources, third-party
bridge licensing/signing policy, code signing, `%APPDATA%` vs `%LOCALAPPDATA%` for
logs, and the H8c on-device checklist (owner must run it; an agent must not).

**One addition I would make to that list** (see Finding #2 below): the owner's
actual GPU (vendor/model/driver, D3D11 feature level, `WGL_NV_DX_interop2`
support) is never characterized anywhere in the recon, yet the entire
decode/render path and the 80 MB budget are conditioned on it. This belongs next
to the H8c checklist as an owner pre-implementation action, not discovered
mid-build.

---

## 2. Correctness and risk

- **GPU/device-loss failure mode is absent, and the stated reconnect logic cannot
  recover from it.** `architecture.md` §4.5 only triggers reconnect on "every
  error from retina or the decoder, and a stall." A D3D11 device-removed/reset
  event (driver crash, driver update, GPU hot-swap, or simply a laptop
  sleep/resume or RDP/session-lock cycle) invalidates the single shared
  `ID3D11Device` that **every** decoder and every tile's DXGI/WGL interop texture
  depends on (§4.1, §4.2). Re-opening the RTSP session (what §4.5 actually does)
  will not fix a dead GPU device — the decoder thread will keep failing on
  `hw_device_ctx`, so the app would reconnect forever without ever recovering,
  with no path back to `Live`. Nothing in ADR-0005 or the testing strategy (§8)
  exercises this. **This is the review's top risk**, because it is silent until
  the first driver event, which on consumer Windows hardware is not rare (driver
  updates, GPU sleep states).
- **RAM budget reads like a measured number but is a stack of unverified
  estimates.** `architecture.md` §4.6 presents "≤ 71 MB, 9 MB margin" to one
  significant figure, but every row says "Estimate" or "first spike measures it,"
  and the eframe/glow baseline itself (`rust-stack` "UI") is quoted as "~31 MB
  task manager / ~54 MB working set" from someone else's example app, not
  CamDeck. Compounding four unverified estimates into a 9 MB margin against an
  80 MB hard target is optimistic; a 15–20% miss on any one line item fails G1
  outright. The design already names Spike S1 as the gate (ADR-0005), but the
  implementation plan should make it literally the first task, blocking all
  other `camdeck-media`/`camdeck-app` work, not just "early."
- **Secret-store-unavailable is an unhandled failure mode.** ADR-0007 and
  `architecture.md` §6.2 assume Windows Credential Manager (DPAPI) always works
  and only guard against *concurrent-write* loss (keyring issue #20). There is no
  `Error` variant or UI behaviour defined for the store being unreachable
  (Credential Manager service disabled by policy, a roaming profile that hasn't
  loaded, DPAPI master key issues). The task asked specifically about this
  failure mode; it is not covered anywhere in the error table (§7.1) or the
  bridge error-code mapping.
- **Crate boundaries: no cyclic-dependency risk found.** I checked the dependency
  table in `architecture.md` §2 against the mermaid diagram: `bridge-proto` has
  no workspace deps, `media`/`lan`/`config` depend only on `core`, `bridge-host`
  depends on `core` + `bridge-proto`, and only `app` sits above everything. This
  is clean; no churn risk from the crate split itself. The one acknowledged
  coupling cost — keeping `lan` and `BridgeProvider` trait implementations in
  sync (ADR-0002 consequences) — is real but already named, not hidden.
- **Config/layout schema has a `version` field but no migration policy or test**
  (ADR-0008, §6.1). Fine for v1 (`version = 1` only), but nothing says what a
  `version = 2` reader does with old files, so this will be designed under
  pressure during the first format change instead of now.
- **Missing test coverage for the one `unsafe`, highest-risk code path.** The
  testing strategy (§8, ADR-0009) is thorough for everything *except* the actual
  D3D11↔GL interop and device-loss handling: CI has no real GPU (WARP fallback),
  so the perf gate and the interop path are validated only "manually on hardware
  like the owner's," before release. Given Finding #1, there is currently no
  test anywhere (automated or manual-checklist) for a simulated or real
  device-loss event.
- Reconnect/backoff, bridge supervision, ONVIF auth fallback, and WS-Discovery
  duplicate suppression are all well specified and each has a named test in §8 —
  no gaps found there.

---

## 3. Over-engineering (YAGNI candidates for v1)

- **Four of nine-to-ten crates exist only to support a bridge protocol that ships
  zero real bridges in v1** (`bridge-proto`, `bridge-host`, `bridge-fake`,
  `bridge-conformance` — architecture.md §2, design spec §6.7: "No vendor bridge
  ships"). The separation is well-argued for a future third-party bridge author
  ("any language, any author" — ADR-0003), but today the only consumer of
  `bridge-proto` is the project's own `bridge-host` and `bridge-fake`. Proposal:
  keep the protocol *document* and JSON Schema frozen now (so the seam is real
  and tested), but consider whether `bridge-proto` and `bridge-host` need to be
  separate **crates** before a second, external bridge author actually exists —
  or accept the split deliberately as the price of "the seam is tested from day
  one" (design spec §5) and move on. Either way it's worth a one-line ADR note
  acknowledging the v1 cost.
- **The one-time EZVIZ Studio importer is a lot of machinery for two cameras.**
  It requires: candidate-path search for an unlocated sqlite file (`studio
  "Open items"` admits the location is unknown), read-only sqlite access,
  INI/XML parsing for three more file formats, synthetic-fixture unit tests that
  assert no secret leaks, and a file picker as a fallback — all to recover a
  **name, an IP, and a layout** for two devices whose secrets must be re-entered
  by hand regardless (ADR-0007, design spec §6.5). For the owner's actual
  install size (2 cameras), manually adding them is comparable effort to
  building and testing this importer. Proposal: cut scope to "seed the snapshot
  folder path from `AppConfig.ini`" only, or drop the importer from v1 entirely
  and revisit if the owner has more cameras later.
- Everything else is appropriately minimal: the capability model deliberately
  stops at structs for `Audio`/`Playback`/`Events` instead of adding unused
  traits (architecture.md §3 note: "adding a trait now would be speculative"),
  `lan` merges RTSP+ONVIF instead of splitting them, and no `onvif`/`utils`/
  `ui-widgets` crates were created. This restraint is good and should be kept.

---

## 4. Top 10 findings

| # | Severity | Doc / section | Finding | Fix |
|---|---|---|---|---|
| 1 | **Blocker** | `architecture.md` §4.2/§4.5, ADR-0005 | No design for D3D11 device-loss (driver reset/update, sleep-resume, GPU hot-swap). The stated reconnect path (re-open RTSP) cannot recover from a dead shared `ID3D11Device`; every tile would loop "Reconnecting" forever. | Add a `DeviceLost` pipeline state: detect `DXGI_ERROR_DEVICE_REMOVED`/`DEVICE_RESET` from the decoder thread, tear down all decoder contexts and interop texture registrations, recreate the shared device, and replay all open streams — distinct from, and layered under, the existing per-stream reconnect. Add it to ADR-0005 and to the test list even if only exercised via a fault-injection flag. |
| 2 | **Major** | design spec §11.7, ADR-0005, `rust-stack` "UI"/"Decode" | The owner's GPU (vendor/model/driver, D3D11 feature level, `WGL_NV_DX_interop2` support) is never characterized, yet the whole render path and RAM budget are conditioned on it. It's missing from the otherwise-thorough on-device checklist. | Add GPU vendor/model/driver version and interop-extension support to the owner's pre-implementation checklist, run it before Spike S1, not during it. |
| 3 | **Major** | `architecture.md` §4.6 | RAM budget is shown to a 9 MB margin against an 80 MB target while every contributing number is explicitly an unverified estimate ("first spike measures it"). Stacked, a single 15–20% miss fails G1. | Make Spike S1 the literal first implementation task (blocks all other `camdeck-media`/`camdeck-app` work), and track an internal working target (e.g. 60–65 MB) rather than the external 80 MB number, to leave real margin. |
| 4 | **Major** | ADR-0007, `architecture.md` §6.2, §7.1 | No failure mode or `Error` variant for the secret store (Credential Manager) being unreachable — policy-disabled, unmounted roaming profile, DPAPI failure. | Add an explicit error (e.g. `Error::SecretStoreUnavailable`) with a UI message, and decide the fallback behaviour (refuse camera add vs. in-memory-only password for the session). |
| 5 | **Major** | `architecture.md` §8, ADR-0009 | No automated or manual test exists for device-loss/GPU-reset recovery (consequence of #1); CI's WARP fallback and the manual perf gate don't cover it either. | Add a fault-injection switch to the perf/manual test harness that forces a simulated device-removed error, and assert the app recovers rather than hangs. |
| 6 | Minor | ADR-0008, `architecture.md` §6.1 | `config.toml`/`layout.toml` carry a `version` field but no migration policy or test is defined for when it changes. | Write the version-dispatch skeleton now (`match version { 1 => …, other => Err }`) so a v2 format is additive. |
| 7 | Minor | design spec §6.1 | v1 scope lists "add a camera" but never "edit a camera"; ambiguous whether a typo in host/port requires full remove-and-re-add (and secret re-entry). | Decide explicitly: allow in-place edit of non-secret fields; only prompt for the secret again if the credential target changes. |
| 8 | Minor (over-engineering) | `architecture.md` §2 | 4 of ~9–10 v1 crates (`bridge-proto`, `bridge-host`, `bridge-fake`, `bridge-conformance`) exist to serve a protocol with zero real v1 consumers. Reasonable for future-proofing, but worth a deliberate note of its v1 cost. | Either accept as the stated price of "the seam is tested from day one," or fold `bridge-proto`+`bridge-host` until a second, external bridge author exists. Record whichever is chosen in a one-line ADR amendment. |
| 9 | Minor (over-engineering) | design spec §6.5, `architecture.md` §6.3 | The one-time EZVIZ Studio importer (unlocated sqlite file, INI/XML parsers, synthetic fixtures) is heavy for 2 cameras whose secrets can't be imported anyway. | Trim to importing just the snapshot-folder default and device names, or drop the importer from v1 scope. |
| 10 | Minor | `architecture.md` §4.7 | Cold-start budget (<1 s) doesn't account for the single-instance mutex check or OpenGL context creation time (shader compile, driver init) before the first frame. | Add both to the perf-report timing breakdown so a slow driver init doesn't silently blow the budget unnoticed. |

---

## Overall assessment

The design is implementable as written for everything except the render path's
failure modes. The crate/trait/protocol layering is unusually disciplined for a
v1 (no cyclic deps, restrained capability model, good over-engineering
restraint almost everywhere) and most "owner decision" items were already
correctly triaged by the design's own author. The one gap serious enough to
block a confident implementation plan is the GPU device-loss story (#1/#2/#5);
everything else here is refinement, not rework.
