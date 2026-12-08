# ADR-0057: Pinned release signature for the in-app updater (minisign, Authenticode later)

- Status: Accepted
- Date: 2026-12-08
- Relates to: ADR-0024 (update check over WinHTTP), ADR-0039 (background update and install,
  section "Future: signature"), ADR-0012 (no TLS crate in `camdeck-app`), ADR-0007 (secrets), the
  release workflow `.github/workflows/release.yml` and `docs/release.md`

## Context

Peeper updates itself from the GitHub Releases of `lethucthanhtu/peeper`. Today the updater
(`src/camdeck-app/src/update/`) does this:

- `check` (`mod.rs`) reads `releases/latest` over HTTPS through WinHTTP. It ignores drafts and
  prereleases and requires a version strictly newer than the running one (no downgrade). The MSI
  asset `Peeper-<v>-x64.msi` and the `Peeper-<v>-x64.msi.sha256` asset must both have exactly the
  URL `https://github.com/<repo>/releases/download/v<v>/<name>`. Hosts are limited to GitHub
  (`url.rs`).
- `download` fetches the one-line `.sha256` asset, then the MSI, and keeps the MSI only when the
  size and SHA-256 match.
- `verify_package` (`install.rs`) opens the MSI and accepts it only when `UpgradeCode` and
  `ProductName` match. Both values are public, in the repo's `installer/peeper.wxs`.
- The detached helper (`helper.rs`) re-hashed the MSI against the same `.sha256` value, called
  `HelperOs::verify_signature`, then ran `msiexec`. `verify_signature` defaulted to `Ok(())`, and
  the Windows implementation did not override it (ADR-0039, "Future: signature").

The publish path today (`release.yml`, read on 2026-12-07):

1. Pushing a tag `v*` starts the run. `gate` checks that the tagged commit is an ancestor of
   `origin/main` and that the tag equals the `Cargo.toml` version.
2. `windows` builds the MSI from the tagged commit with pinned and hash-checked tools, smoke-tests
   it, and writes the `.sha256` file. No job uses a cache.
3. `publish` (the only job with `contents: write`, `GITHUB_TOKEN`) re-checks every hash, creates
   the release as a draft, uploads every asset, then publishes it as latest.
4. `scripts/release.ps1` is the manual equivalent: it runs on the owner's PC, writes the
   `.sha256`, tags, and runs `gh release create`.

The MSI is not code-signed (`docs/release.md`). The Android release APK is signed with the owner's
keystore in a protected Environment, but nothing Windows-side is.

### Problem (CWE-494, Download of Code Without Integrity Check, Medium)

The SHA-256 comes from the same release as the MSI. Anyone who can publish to that release can
replace both files, and every check above still passes: the URLs are the right ones, the hash
matches, the UpgradeCode and ProductName are public. "Who can publish" includes:

- a stolen or leaked GitHub token or session of an account with write access to the repo,
- an owner or maintainer account that is taken over,
- a compromised step in the `publish` job (it holds a write token),
- a person who can edit assets of a published release through the API.

So integrity reduces to "whoever controls the GitHub release", while the MSI runs `msiexec` as an
installer with the rights of the user (a per-machine MSI elevates). A hash only protects against
transport corruption and against a CDN that is not GitHub. It does not authenticate the publisher.
What is needed is a signature whose private key is not reachable from GitHub, and whose public
half is inside the binary the user already runs.

### Facts checked on 2026-12-07

- `minisign-verify` 0.3.0 on crates.io: licence MIT, no dependencies (the API returns an empty
  list), crate size about 24 kB, description "Minisign signature verification for files and
  streams with Ed25519". Last release 2026-09-25.
- `deny.toml` allows MIT. The crate has no dependency, so it adds no TLS crate and no new licence,
  and `scripts/check-deps.ps1` rule 4 (no TLS crate in `camdeck-app`) is unaffected.
- Not re-verified today and taken from memory of the projects' documentation: Tauri's updater and
  Sparkle sign update payloads with a detached minisign or ed25519 signature and embed the public
  key in the app, which is the model proposed here. Code-signing certificate prices, hardware
  token rules and eligibility for managed signing services change often; check them before any
  purchase.

## Considered options

### A. minisign (ed25519) detached signature, public keys embedded

Each MSI is signed with minisign and `Peeper-<v>-x64.msi.minisig` is published next to it. The
app embeds the owner's public key and verifies the signature after the download, before the file
is kept for installation.

Good: no certificate to buy, no CA. Verification is offline, a few hundred lines of pure Rust (the
crate), no TLS crate and no OS dependency, so the same code could also serve a Linux or mobile
updater later. The private key can live entirely off GitHub. One format, easy to inspect with the
stock `minisign` tool.
Bad: not Authenticode, so Windows and SmartScreen still see an unsigned MSI. Key custody and
rotation become part of the release process. A lost key with no spare locks existing installs out
of auto-update (they need a manual install of a build with a new key, see "Rotation and loss").

### B. Authenticode signature on the MSI, signer pinned

Sign the MSI with a code-signing certificate. The helper calls
`WinVerifyTrust` on the file, then reads the signer certificate from the verification state and
compares it with a pinned identity before `msiexec`.

Good: the signature is understood by Windows. Signed installers reduce SmartScreen friction (for a
fresh certificate the reputation still has to build up). The helper had a stub hook for it
(`HelperOs::verify_signature`).
Bad: a certificate costs money every year, and issuance and key storage rules are strict (the CA
side requires hardware-protected keys for new code-signing certificates, which makes signing from
a GitHub-hosted runner awkward). The check must pin more than "some trusted chain": any valid
code-signing certificate from any vendor would otherwise pass. Pinning the leaf thumbprint breaks
at every renewal, so the pin should be subject plus issuer (or the public key hash, if the key is
kept across renewals). The signature must carry an RFC 3161 timestamp, or it dies with the
certificate. Revocation checks need the network. It is Windows-only code in an `unsafe`-allowed
module (`helper_win.rs`), harder to unit-test than A.

### C. Status quo plus hardening of the GitHub side only

Immutable releases, tag protection, required reviewers on publish, short-lived tokens. All of this
is worth doing, but it still leaves the trust root on GitHub: it makes a takeover harder, it does
not make a takeover harmless.

## Decision

Adopt A. Accepted by the owner on 2026-12-08. Keep B as an optional later step for SmartScreen and
Windows-native trust: the minisign check stays as the authenticity check even after the MSI is also
Authenticode-signed, because it pins a key only the owner holds and needs no CA.

The proposal of 2026-12-07 was reduced to what is built, and two of its choices changed on
purpose: CI signs (instead of the owner signing offline after the build), and one key is pinned
(instead of `current` plus `next`). The sections below describe what is in the code. The trade-offs
of both changes are stated under "Key custody" and "Rotation and loss".

### Algorithm and verifier

- minisign, Ed25519, prehashed signatures (the default of current minisign, so large files are
  hashed, then signed). Legacy, non-prehashed signatures (`-l`) are refused.
- The signature file is the standard `<asset name>.minisig`. The app checks it with the
  `minisign-verify` crate (MIT, no dependencies, so no TLS crate and no `deny.toml` change) in
  `src/camdeck-app/src/update/release_key.rs` (`verify_file`).
- Anyone can check a download by hand with the stock `minisign` tool (`SECURITY.md`, "Verify a
  release").

### What is signed and how the name is bound

- The MSI file bytes. CI also signs the APKs and the IPA with the same key, but the app checks
  only the MSI.
- The trusted comment of the signature is covered by minisign's global signature. CI writes it as
  `timestamp:<unix time> file:<asset name> Peeper <version>`. The app requires one word of it to be
  exactly `file:<MSI file name>`. This binds the signature to one file name. Without it an attacker
  with only GitHub access could take an old, genuinely signed MSI, upload it as `Peeper-9.9.9-x64.msi`
  with a matching `.sha256`, and the signature would verify. The no-downgrade rule compares the tag,
  not the bytes, so it does not stop that. (The version in the comment is informational; the app
  does not parse it. A replay under the same file name is not possible, because the name carries the
  version and a release holds one MSI of that name.)
- minisign writes the file name exactly as given to `-m` into `file:`. A manual signature must
  therefore be made from the MSI's folder with the bare name: `cd <folder>; minisign -Sm
  Peeper-<v>-x64.msi -t "... file:Peeper-<v>-x64.msi ..."`. `scripts/release.ps1` refuses a
  signature whose trusted comment lacks `file:<name>`.
- The `.sha256` stays as a second check (early, cheap, and used to resume a download). It is not an
  authenticity check.

### Where it is verified

- In `download` (`update/mod.rs`). The app fetches `<msi>.minisig` first (at most 4 KiB, the exact
  release-download URL of the MSI plus `.minisig`), so a release without one costs no MSI download.
  It then downloads the MSI, checks size and SHA-256, verifies the signature against the pinned key
  and only then renames the `.part` file to the final name. A finished MSI that is already in the
  staging folder is verified again before it is offered.
- The pinned key is the constant `RELEASE_PUBLIC_KEY` in `update/release_key.rs`: the `RW...` line
  of the owner's `minisign.pub`. It is the only copy CI uses: the `gate` job of `release.yml` reads
  it from the tagged commit, fails when it is empty or malformed, and `publish` verifies every
  signature against the key installed copies trust (the key pinned by the previous `v*` tag when it
  pins one, otherwise this one). There is no second copy in a repository variable to drift.
- The app keeps the verified `.minisig` next to the staged MSI and passes its path to the detached
  helper (`--sig`). The helper opens the MSI once, with share mode `FILE_SHARE_READ` only, so no
  other process can write, rename or delete it while the handle is open. Over the bytes of that
  handle it checks the SHA-256 against the `.sha256` value and the minisign signature against the
  pinned key (`release_key::verify_reader`), runs `msiexec` only when both pass, and keeps the
  handle open until `msiexec` exits. A swap in the user-writable staging folder after the app's
  check is therefore caught or blocked; a failure reports "unverified" and nothing is installed.

### Failure behaviour (fails closed)

- A missing `.minisig` (HTTP 404), a signature that does not parse or is too large, a signature
  made by another key, a changed MSI, a trusted comment that does not name the file, or no pinned
  key: the update is not installed. The staged file is deleted. None of these is transient, so
  none is retried.
- There is no fallback to SHA-256 alone, in any case. A silent fallback would let an attacker delete
  the `.minisig` asset.
- The update dialog shows one message for each case and a link, "Open the release page", that opens
  the release page for a manual download.
- If `RELEASE_PUBLIC_KEY` is empty or malformed (it was empty until 2026-12-08), the build has no key to check with, reports "This build cannot check release
  signatures" and installs no update. This is intended: a build must not install anything it cannot
  verify.
- CI cannot publish an unsigned release. `release.yml` fails the `publish` job before anything is
  created on GitHub when the secret `MINISIGN_SECRET_KEY` is missing or malformed, when the tagged
  commit pins no valid `RELEASE_PUBLIC_KEY` (then `gate` already fails), and when a signature does
  not verify against the key the app trusts.
  `scripts/release.ps1` requires a `.minisig` for the MSI, fails without minisign on `PATH` or a
  valid pinned key, verifies the signature with the key the app trusts (as `gate` picks it) and
  uploads it as a third asset.

### Key custody

- Only the owner generates and holds the secret key, with `minisign -G -W` (no passphrase, so CI can
  use it without a prompt). The `.key` file is kept offline, on encrypted media with a second copy
  elsewhere, and its whole content is stored as the secret `MINISIGN_SECRET_KEY` of the GitHub
  Environment `release`, which only `v*` tags may use and only the `publish` job names (not a
  repository-wide secret).
  Nobody else, no agent and no script of this repository ever sees it. The repository holds the
  public key only.
- `release.yml` uses the secret on the signing step of the `publish` job alone (the one job that
  runs on `v*` tags and has write rights). It writes the key under `umask 077` to `$RUNNER_TEMP`,
  never echoes it, and removes the file in a step that runs `always()`. minisign 0.12 is downloaded
  from its official release by exact version and used only after its SHA-256 matches the pinned value.
- This is the weaker variant that the proposal of 2026-12-07 described for CI signing, and the
  limit has to be said plainly. The key exists as a GitHub secret and is unencrypted, so a person
  who controls the repository settings or can change the workflow of a tag run can read or use it.
  Signing in CI protects against a swapped release asset, a hijacked release page or a stolen
  token that cannot change secrets or workflows. It does not protect against a full takeover of the
  repository or the owner account, and it signs whatever the build produced, so a compromised build
  would be signed. The offline copy is for recovery and rotation, not for day-to-day signing.
  Hardening the GitHub side (2FA with a hardware key, `v*` tag protection, a required-reviewer
  Environment for the secret) reduces this and is tracked as gap 2 of the threat model.

### Rotation and loss

One key is pinned, with no spare. Rotation therefore has to be done while the old key still works.

- Planned rotation: generate a new pair offline. Release N carries the new `RELEASE_PUBLIC_KEY` in
  the app but is still signed by CI with the old key, so the secret `MINISIGN_SECRET_KEY` stays on
  the old key until release N is published; CI checks release N against the key of release N-1.
  Builds that trust only the old key accept release N, and from then on trust only the new key.
  After that, replace the secret with the new key, retire the old key, and put the new `RW...` line
  into `SECURITY.md`. Release N+1 is the first one signed with the new key.
- Key compromised (or the secret leaked): revoke by speed. Generate a new pair, ship a build with the
  new key as soon as possible and replace the secret and variable. Be honest about what this does
  not do: installed copies still trust the old key until they take that update, and an attacker who
  holds the old key and can publish can serve them a malicious update first. There is no kill
  switch. Announce it in the release notes and in `SECURITY.md`.
- Key lost, with no copy: nothing can sign an update that installed copies accept. A build that
  carries a new key must be installed by hand from the release page. The owner publishes the new
  `RW...` line in `SECURITY.md` and on a second channel, and users check the download with
  `minisign -Vm <file> -P <new key>` before they run it. That build then updates normally.
- Not covered: a freeze attack where an attacker withholds the newest release, so a user stays on an
  old signed version.

### First release with a verifier

Copies that exist today have no verifier and install by SHA-256, so the first release that carries
it is delivered the old way, and that one step cannot be protected. Every release after it is
checked. Two owner tasks follow from this and are listed in `docs/release.md`: put the real
public key into `RELEASE_PUBLIC_KEY` before that first release is built (a build with an empty key
installs nothing, itself included), and make sure the next release is signed and verified on the
owner's PC with `minisign -Vm` before it is announced.

### What this changes in the repo

- `src/camdeck-app/src/update/release_key.rs` and `update/mod.rs` (the check; commit `081fab3`),
  `.github/workflows/release.yml` (commit `ecaa609`), `scripts/release.ps1` (commit `8534fcf`).
- Docs: `SECURITY.md` ("Verify a release"), `docs/release.md` (owner setup),
  `docs/security/threat-model.md`, `docs/reviews/security-audit-2026-12.md` (SEC-04),
  `docs/user-guide.md`, `CHANGELOG.md`.
- ADR-0039's section "Future: signature" is superseded by this ADR: the signed object is the MSI
  itself, with a key held by the owner and pinned in the app, not the `.sha256` file.

### Tests

All tests use throwaway key pairs made in memory for one run. No real key and no secret enters the
repository. They cover: a good signature; a signature by another key; a changed file; garbage,
empty and oversized signatures; a trusted comment that names another file or none; the trusted
comment parser; an empty or malformed pinned key; a missing signature asset (nothing is downloaded);
no fallback to SHA-256; and the update dialog showing "Open the release page" for these cases and
not for others. A test also checks that `RELEASE_PUBLIC_KEY` is either empty or a valid key.

## Consequences

Good:
- A swapped release asset, a hijacked release page or a stolen token without secret access can no
  longer ship an update that installs. The attacker would also need the signing key.
- No certificate to buy, no CA, and the check works offline.
- `peeper.exe` stays free of TLS crates and gains one MIT crate with no dependencies.
- Releases are signed automatically; no manual step slows a release.
- Anyone can verify a download with a stock tool and one public key line.

Bad:
- The secret key is a GitHub secret and unencrypted. A takeover of the repository settings or of the
  owner account defeats the protection (see "Key custody").
- One key and no spare: a lost key means a manual install of a build with a new key.
- The first release with a verifier is still delivered by SHA-256 only.
- Until the owner sets the key, a release cannot be published and no build installs updates.
- Windows and SmartScreen still see an unsigned MSI. A minisign signature is not a publisher
  identity for the OS.
- One more format (`.minisig`) and one more asset in the release contract of ADR-0024.

## What would change this decision

- The owner wants SmartScreen trust or a publisher name on the installer: add B, with minisign kept
  or dropped depending on how the pinned certificate is held.
- Stronger custody is wanted: move signing back to the owner's PC (a draft release that the owner
  signs and publishes) or to a gated Environment with a second reviewer, and pin a second key one
  release ahead so that a loss or a revocation does not need a manual install.
- A hardware token for Ed25519 signing becomes practical for the owner: change the key custody (not
  the verifier idea).
- The build is made reproducible: rebuild and compare before signing, closing the compromised-CI gap.

## Owner tasks

These need the owner and cannot be done by an agent. The steps are in `docs/release.md`.

1. Generate the key pair offline with `minisign -G -W`. Keep the `.key` file safe, with a second copy.
2. Create the Environment `release`, restricted to `v*` tags.
3. Add `MINISIGN_SECRET_KEY` (the content of the `.key` file) as a secret of that Environment.
4. Put the `RW...` line of the `.pub` file into `RELEASE_PUBLIC_KEY` in `src/camdeck-app/src/update/release_key.rs`
   (remove the `TODO(owner-pubkey)`), and replace `<OWNER_PUBLIC_KEY>` in `SECURITY.md`,
   `docs/release.md` and `docs/user-guide.md`.
5. Do this before the release that is meant to be the first verifier build.

Done on 2026-12-08: key id `910C6AE224B78FD9` is pinned, the Environment `release` is limited to
`v*` tags and holds `MINISIGN_SECRET_KEY`. The secret key is kept offline by the owner.

## Alternatives rejected

- Sigstore (cosign, keyless) and GitHub artifact attestations. They sign with a short-lived
  certificate tied to the workflow's OIDC identity and log it in a transparency log. They prove
  "this workflow built it", which is the same trust root as the release itself: whoever can run or
  alter the workflow gets a valid attestation. They do not say the owner approved it. Verifying them
  offline needs the Sigstore trusted root (a TUF-distributed root with rotation), the certificate
  chain, the signed certificate timestamp and the log inclusion proof, in a verifier inside
  `peeper.exe` without a TLS crate. The full `sigstore` Rust crate has a large dependency tree
  that was not checked against `deny.toml` and would likely hit the TLS bans. A later
  `gh attestation verify` step in CI is useful as an extra build-provenance record, not as the
  update gate.
- Sign the `.sha256` file instead of the MSI (the second bullet of ADR-0039). One more indirection
  with no gain: signing the MSI bytes directly is simpler and verifiable on its own.
- Authenticode only, now. It buys SmartScreen help but costs money and key-handling work up front,
  and a loose "any trusted chain" check would not pin the owner. Kept as a later option.
- Two pinned keys (`current` and `next`) and offline signing of a draft release by the owner. Better
  custody and a spare key, but a manual step in every release. The owner chose automatic signing in
  CI with one key, accepting the weaker custody described above.
- Lenient first release ("verify if present"). Rejected above.
- Hash only, with the `.sha256` moved to another host. Any host the attacker controls through the
  same account is not independent, and an independent host is a new service to run.


## Sources

- https://crates.io/crates/minisign-verify (version, licence, size and dependency list read on
  2026-12-07 through the crates.io API)
- https://jedisct1.github.io/minisign/ (format, trusted comments, prehashed signatures)
- https://github.com/jedisct1/rust-minisign-verify (API; the app uses `verify_stream`, which checks
  the signature and the trusted comment)
- https://learn.microsoft.com/en-us/windows/win32/api/wintrust/nf-wintrust-winverifytrust
- https://docs.sigstore.dev/ and https://docs.github.com/en/actions/security-for-github-actions/using-artifact-attestations
- https://cwe.mitre.org/data/definitions/494.html
- Repo: `src/camdeck-app/src/update/{mod,install,msi,helper,helper_win,url}.rs`,
  `.github/workflows/release.yml`, `scripts/release.ps1`, `docs/release.md`, `deny.toml`
