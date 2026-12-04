# ADR-0037: Licence and public source (MIT OR Apache-2.0, UniFFI MPL-2.0, RE clause)

- Status: accepted
- Date: 2026-12-04

## Context

The repository is now public (owner decision 2026-12-04). The licence must be compatible with:

- First-party code (all `src/**`, `scripts/**`, `installer/**`, `tests/**`, `assets/**`).
- UniFFI crates (`uniffi`, `uniffi-bindgen`, `uniffi-macros`) which are MPL-2.0.
- FFmpeg (LGPL-2.1-or-later) dynamically linked on desktop only.
- JNA (Apache-2.0) used by Android code.
- Any future store submission.

The owner also gave explicit permission on 2026-11-23/24 for reverse engineering of vendor
protocols and the DLLs in `E:\Applications\Ezviz Studio` for interoperability with the user's
own devices. That permission was written into `AGENTS.md` (the "stays private" clause). It must
be updated for a public repository.

## Decision

### First-party licence

**Keep `MIT OR Apache-2.0` for all first-party code.**

- Both are permissive and allow static and dynamic linking.
- `MIT OR Apache-2.0` is compatible with UniFFI's MPL-2.0 (file-level copyleft). MPL-2.0
  section 3.3 allows combining MPL code with permissive code in a larger work; the result can
  be distributed under the permissive licence. The MPL copyleft only applies to the MPL files
  themselves.
- FFmpeg is LGPL-2.1-or-later, **dynamically linked** on desktop. `MIT OR Apache-2.0` allows
  this. The desktop build does not statically link FFmpeg.
- JNA on Android is Apache-2.0. Compatible.
- Store-friendly: both MIT and Apache-2.0 are accepted by Apple and Google.

### UniFFI (MPL-2.0)

The `uniffi*` crates are MPL-2.0. `deny.toml` gets a licence exception scoped to the
`uniffi*` crates in the mobile crate's dependency tree. This is file-level copyleft only; it
does not extend to first-party code.

### Public source clause (replaces the AGENTS.md "stays private" clause)

The following replaces the "The app stays private..." bullet in `AGENTS.md` (lines 41-51).
Everything else in `AGENTS.md` is unchanged.

> **The source is public.** The owner allows (2026-11-23/24) reverse engineering of vendor
> protocols and of the DLLs installed in `E:\Applications\Ezviz Studio` for interoperability
> with the user's own devices. Static or dynamic analysis with Ghidra, rizin or debuggers,
> capturing traffic of the owner's own devices, and re-implementing the protocols are permitted.
> Never commit, copy or redistribute vendor binaries, DLLs, keys or extracted secrets.
> Recon notes in `docs/recon/` must not contain secrets.
>
> Never modify, copy or redistribute vendor files. Never run `EzvizStudio.exe`, its updater
> or installer. Never let vendor DLLs write into their folder. Never log in to the owner's real
> accounts or move a real camera without asking.
>
> Distribution is **sideload only** (debug APK, unsigned .ipa). Any store submission or
> public release that includes the reverse-engineered EZVIZ path needs the owner's explicit
> approval after legal review.
>
> This is not legal advice. The open legal question is the ToS and anti-circumvention risk of
> publishing the reverse-engineered path in a public repository. The owner will decide.

### Enforcement

- `AGENTS.md` holds the clause so every agent sees it.
- `scripts/check-deps.ps1` and `cargo deny check licences` enforce the licence list.
- The `deny.toml` exceptions for `uniffi*` (MPL-2.0) and `webpki-root-certs` (CDLA on
  non-Windows) are recorded there.
- No vendor binaries are committed. The hard rules in `AGENTS.md` forbid copying anything
  from `E:\Applications\Ezviz Studio`.

## Consequences

- Good: the licence is permissive, store-compatible, and compatible with all transitive
  dependencies.
- Good: the RE clause is explicit, time-stamped and separate from the licence.
- Good: the open legal question is named so the owner can seek qualified counsel before any
  store release.
- Bad: the RE path in a public repo may attract ToS or anti-circumvention claims. The
  sideload-only rule and the owner-approval gate are the mitigation until legal review.
- Bad: the MPL-2.0 exception in `deny.toml` must be maintained if UniFFI adds new crates.

## Alternatives considered

1. **GPL or LGPL for first-party code.** Rejected: would force the whole work to be GPL if
   linked with MPL code, and is not store-friendly.
2. **Dual-licence MIT/Apache-2.0 with a "no commercial use" rider.** Rejected: that is not
   an OSI-approved licence and breaks compatibility with the ecosystem.
3. **Keep the repo private.** Rejected: the owner decided it is public.
4. **Remove the EZVIZ RE path from the public repo.** Rejected: the owner wants to keep it
   (the Open Platform is not free after the trial). The clause and the approval gate handle
   the risk.

## Sources

Owner decisions 2026-12-04 and 2026-11-23/24; ADR-0012, ADR-0035, ADR-0036; `deny.toml`;
`AGENTS.md` lines 41-51; `THIRD_PARTY_NOTICES.md`; MPL-2.0 section 3.3; UniFFI crate
licences.

### Open owner questions (not decided in this ADR)

- Legal review of publishing the reverse-engineered EZVIZ path in a public repository.
- Promoting the repo or sharing binaries beyond personal sideload.
- Acceptance of the free Apple ID 3-app limit and 7-day re-sign cycle.
- Whether a pure-Rust EZVIZ cloud video path is possible (ADR-0035 "Not in wave 4").
