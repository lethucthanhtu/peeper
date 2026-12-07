# ADR-0052: Pinned release signature for the in-app updater (minisign, Authenticode later)

- Status: Proposed
- Date: 2026-12-07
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
- The detached helper (`helper.rs`) re-hashes the MSI against the same `.sha256` value, calls
  `HelperOs::verify_signature`, then runs `msiexec`. `verify_signature` defaults to `Ok(())`, and
  the Windows implementation does not override it (ADR-0039, "Future: signature").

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

CI or the owner signs each MSI with minisign and publishes `Peeper-<v>-x64.msi.minisig` next to
it. The app embeds public keys and verifies the signature after the download and again in the
helper, before `msiexec`.

Good: no certificate to buy, no CA. Verification is offline, a few hundred lines of pure Rust (the
crate), no TLS crate and no OS dependency, so the same code could also serve a Linux or mobile
updater later. The private key can live entirely off GitHub. One format, easy to inspect with the
stock `minisign` tool.
Bad: not Authenticode, so Windows and SmartScreen still see an unsigned MSI. Key custody and
rotation become part of the release process. A lost key with no spare locks existing installs out
of auto-update (handled by the second embedded key, below).

### B. Authenticode signature on the MSI, signer pinned

Sign the MSI with a code-signing certificate. The helper's `verify_signature` calls
`WinVerifyTrust` on the file, then reads the signer certificate from the verification state and
compares it with a pinned identity before `msiexec`.

Good: the signature is understood by Windows. Signed installers reduce SmartScreen friction (for a
fresh certificate the reputation still has to build up). The hook already exists in
`HelperOs::verify_signature`.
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

Adopt A as the near-term enforcement. Keep B as an optional later step for SmartScreen and
Windows-native trust. A and B do not exclude each other: the minisign check stays as the
authenticity check even after the MSI is also Authenticode-signed, because it pins a key only the
owner holds and needs no CA. This ADR is a proposal: nobody generates keys, changes the workflow
or publishes a release with a signature before the owner approves each step below.

### What is signed

- The MSI file bytes. The signature file is the standard minisign file
  `Peeper-<v>-x64.msi.minisig` (prehashed ed25519, the default of current minisign; the verifier
  runs with legacy, non-prehashed signatures disallowed).
- A trusted comment, itself covered by minisign's global signature, in one fixed format:
  `peeper-release v1 file=Peeper-<v>-x64.msi version=<v>`.
- The verifier parses the comment strictly and requires `file` to equal the asset name and
  `version` to equal the release version from the tag. This binds the signature to one version.
  Without it, an attacker with only GitHub access could take an old, genuinely signed MSI
  (say 0.5.0), upload it as `Peeper-9.9.9-x64.msi` with a matching `.sha256`, and the signature
  would still verify. The existing no-downgrade rule compares the tag, not the bytes, so it does
  not stop that. A mismatch is refused.
- The MSI `ProductVersion` is not read today. It could be compared with the trusted comment as an
  extra check at implementation time (`msi.rs` already opens the database for the identity).
- The existing `.sha256` stays. It gives the early, cheap integrity check and the resume check.
  The signature adds authenticity. If the signed comment also carried the SHA-256, the two assets
  would be tied together, but the signed bytes already do that, so it is left out.

### Where it is verified

- In `download` (`mod.rs`), after the hash check, with the MSI and its `.minisig` in the staging
  folder. A failure deletes both and reports the new error (below). `check` requires the
  `.minisig` asset with exactly the release-download URL, like the other two, and caps its size
  (a few hundred bytes; 1 KiB).
- In the helper through `HelperOs::verify_signature(&self, msi)`: the Windows implementation
  reads `<msi>.minisig` from the same folder and verifies it against the embedded keys. This is
  the check that counts, because the staging folder is user-writable and the helper runs after
  the app exits. The version to compare against comes from the helper's plan (`plan.version`).
  The helper is a copy of the installed `peeper.exe`, so the keys and the verifier come from the
  binary the user already trusts, never from the download.
- A failure in the helper reuses `InstallResult::Unverified` with a clearer error text.

### Public keys: two embedded

- The app embeds two minisign public keys as constants (new file `update/sign.rs`): `current` and
  `next`. A signature is accepted if its key id matches one of them and it verifies. The repo
  holds only public keys (no secret, AGENTS.md); a unit test parses both and checks they differ.
- `next` is a key pair generated at the same time as `current`, whose private half is stored
  separately and not used until a rotation. It exists so that losing or retiring `current` does
  not strand installed copies.

### Key generation and private key storage

- Generate offline, on a machine that is not used for browsing, with the stock `minisign -G`,
  setting a strong passphrase (minisign encrypts the secret key file with it). Do it twice for the
  two keys. Record the public key lines and their key ids in the repo (public) and nothing else.
- Keep each encrypted secret key file on offline, encrypted media, with at least two copies in
  different places. Keep the passphrases in a password manager that is not on the same media. Keep
  the `next` key's media separate from the `current` key's.
- minisign keys are files, not hardware-backed. If the owner wants a hardware token, that points to
  a different tool (for example SSH `sk-ed25519` signatures, or option B with a token), which would
  change the file format and the verifier. This ADR does not take that on.
- Signing is done by the owner on their own PC (below). That is the strongest placement, because
  a takeover of GitHub, a leaked token or a malicious workflow change gives the attacker no signing
  ability at all.
- If the owner decides that CI must sign, the weaker accepted variant is: the encrypted key and its
  passphrase as secrets of a dedicated GitHub Environment (for example `release-signing`) that
  only the `publish` job uses, restricted to `v*` tags, with required reviewers. This protects
  against an unattended run, but the secret exists on GitHub, so anyone who controls the repo
  settings or the owner account can read or use it, and for a repo with one owner the "required
  reviewer" is the owner who is also the attacker's target. It reduces the problem; it does not
  remove it. It would need a second reviewer to mean anything.

### Release procedure (owner signs offline)

The build stays in CI as it is, so the MSI is still built from the tagged commit with pinned
tools. Signing moves to a short owner step before the release becomes visible.

1. The tag is pushed. `windows` builds and smoke-tests the MSI and writes the `.sha256`.
2. `publish` creates the release as a **draft** with all assets, and stops there: it does not call
   `gh release edit --draft=false --latest` for a release that needs a signature. (The updater
   ignores drafts, so nothing is offered yet.)
3. The owner runs a release script on their PC (in the style of `scripts/release.ps1`) that
   downloads the draft's MSI, checks it against the `.sha256` that CI wrote and the hash printed in
   the CI log, signs it with the `current` key and the trusted comment above, verifies the result
   with the same verifier code and the embedded keys, uploads `Peeper-<v>-x64.msi.minisig`, and
   only then publishes the draft as latest.
4. `scripts/release.ps1` (the all-local path) gets the same signing step before `gh release
   create`.

Limit to state plainly: the owner signs the bytes CI produced. A compromised CI build step would
produce a malicious MSI that the owner then signs. Offline signing defeats a stolen token or a
GitHub takeover, not a compromised build. The existing measures (pinned, SHA-checked tools, no
caches, read-only build jobs, SHA-pinned actions) address the build side. Rebuilding on the owner's
PC and comparing hashes would close more, but the build is not claimed to be reproducible, so it
is not part of this decision.

### Rotation and revocation

- Rotation (planned, or after the `current` key is retired): a release N-1 already embeds
  `{current, next}`. Release N is signed with `next`. Release N embeds `{next, new next}`, so the
  old `current` is dropped. Clients on N-1 accept N (signed with an embedded key), then trust the
  new set. A new `next` is generated offline before it is needed.
- Always embed the next key one release ahead. A key that is first shipped in the same release
  that needs it protects nobody.
- Compromise of `current`: sign a release with `next` right away and ship a build that embeds
  `{next, new next}` and no longer lists the compromised key. Clients that update from then on
  reject anything signed with the old key. Say honestly what this does not do: a client that has
  not updated yet still trusts the old key, and an attacker who holds both the old key and the
  release can serve it a malicious update signed with it. Revocation is "stop trusting from the
  next release on", not a kill switch. The mitigation is speed, plus a notice in the release notes
  and the README, and manual download for anyone who is unsure.
- Compromise of both keys, or loss of both: auto-update cannot recover. The fallback is a manual
  install from the release page, verified by the public key fingerprint published in `docs/`
  (and, ideally, on a second channel the owner controls), which then embeds new keys.
- Not covered: a freeze or rollback attack where an attacker withholds the newest release. The
  user stays on an old signed version. The existing no-downgrade check and the signed version
  stop a rollback to an older MSI, not a delay.

### Failure behaviour

- The signature is checked on every update. A missing `.minisig` asset, a signature that does not
  parse, a key that is not embedded, a failed verification, or a trusted comment that does not match
  the file and version: the update is not installed.
- No fallback to hash-only, once enforcement is on. This is a hard failure, not a warning. A silent
  fallback would let an attacker simply delete the `.minisig` asset.
- The user sees one clear message in About and the update dialog, in the existing message style:
  the update could not be verified and was not installed, why in one phrase, and a link to the
  release page for a manual download. The staged MSI and `.minisig` are deleted. It is not a
  transient error (`UpdateError::is_transient` is false), so it is not retried. The details go to
  the log. Candidate new variants: `UpdateError::SignatureMissing` and
  `UpdateError::SignatureInvalid`.
- Transition. Clients that exist today have no verifier and install by hash, so the first release
  that carries it, call it T, is delivered the old way. That one step cannot be protected. T ships
  the verifier with enforcement on from the start: T checks every release newer than itself, and
  the first release that T will see, T+1, must be signed. Publishing T and T+1 with signatures is
  therefore an owner task, and T+1 must be test-verified on the owner's PC with the real verifier
  before it is published. T itself also gets a `.minisig` (it is harmless and lets anyone check it).
  A lenient mode in T ("verify if present") was rejected: it would let an attacker publish T+1
  unsigned to every client on T, and the only gain is a softer first release.
- Escape hatch for a broken signing step: T+1 is not offered until its `.minisig` exists, because the
  release stays a draft. Users on T keep their version until then.

### CI and repo changes (all need the owner's approval; none is made by this ADR)

- `release.yml`: `publish` keeps the MSI release as a draft for the owner to sign, as above. The
  `Verify the assets` step counts files and expects exactly two files per `.sha256` (the
  `n * 2` check); the `.minisig` has no `.sha256`, so that check must allow it. Under the offline
  procedure the `.minisig` is added after the workflow, so only the draft/publish handling and
  that count need a change. Under the CI-signing variant the workflow also gets a gated signing
  step in the Environment named above.
- A release script for signing (or a step in `scripts/release.ps1`), `docs/release.md` (procedure,
  the key custody rules, the rotation steps) and a short public-key fingerprint note in the docs.
- `Cargo.toml` for `camdeck-app` gets `minisign-verify` (pinned), checked with `cargo deny check`
  and `scripts/check-deps.ps1`. No `deny.toml` change is expected (MIT, no dependencies).
- Optional and separate: turn on GitHub immutable releases, tag protection for `v*`, and a second
  reviewer for the publish job. These reduce who can publish; they do not replace the signature.
- ADR-0039's section "Future: signature" should point here when this ADR is accepted. Its
  second bullet (sign the `.sha256` with a CI secret) is replaced by signing the MSI with an
  offline key.

### Tests to add (`update/tests.rs`, `helper.rs`, `sign.rs`)

All use throwaway test key pairs committed only as public keys plus ready-made `.minisig` fixtures
of a few bytes. No real key, and no secret, enters the repo.

- Valid: the MSI bytes, a matching `.minisig` and the right trusted comment verify with each of the
  two embedded keys (the test swaps in test keys through a parameter, not the production
  constants).
- Wrong key: a signature made by a key that is not embedded is refused.
- Tampered MSI: one flipped byte in the file is refused.
- Version mismatch: a genuine signature whose trusted comment says another version (the replayed
  old MSI case) or another file name is refused.
- Missing signature: `check` returns the missing-asset error when there is no `.minisig`; the
  helper refuses when `<msi>.minisig` is absent; no hash-only fallback exists.
- Malformed signature file and an oversized one are refused.
- `.minisig` asset URL that is not exactly the release-download URL is `Untrusted`, like the others.
- Helper: an unsigned or invalid file returns `InstallResult::Unverified` and `msiexec` is not
  started (the existing fake `HelperOs` already records that).
- The two embedded production keys parse and differ.

## Consequences

Good:
- A takeover of the GitHub account, a stolen token or a changed workflow can no longer ship an
  update that installs. The attacker would also need the offline key.
- No certificate to buy, no CA, and the check works offline.
- `peeper.exe` stays free of TLS crates and gains one MIT crate with no dependencies.
- The version-bound signature stops replay of an old signed MSI under a newer tag.
- The helper hook that ADR-0039 prepared is used, and the pure verifier is easy to unit-test.

Bad:
- Every release that the updater should offer needs a manual owner signing step. A release is not
  visible until the owner signs. Release speed and unattended releases suffer.
- Key custody is a real duty: two keys, offline, backed up, with a passphrase. Losing both strands
  every installed copy until a manual install.
- The first release with a verifier (T) is still delivered by hash only.
- Windows and SmartScreen still see an unsigned MSI. A minisign signature is not a publisher
  identity for the OS.
- A compromised CI build still gets signed by an unsuspecting owner (see the limit above).
- One more format (`.minisig`) and one more asset in the release contract of ADR-0024.

## What would change this decision

- The owner wants SmartScreen trust or a publisher name on the installer: add B, with minisign kept
  or dropped depending on how the pinned certificate is held.
- Releases become frequent enough that a manual signing step hurts: move signing to a gated
  Environment with a second reviewer, accepting the weaker custody.
- A hardware token for ed25519 signing becomes practical for the owner: switch the key custody (not
  the verifier idea).
- The build is made reproducible: rebuild and compare before signing, closing the compromised-CI gap.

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
- Verify only in the app, not in the helper. The staging folder is user-writable and the helper
  installs after the app exits, so the helper check is the one that closes the gap.
- Lenient first release ("verify if present"). Rejected above.
- Hash only, with the `.sha256` moved to another host. Any host the attacker controls through the
  same account is not independent, and an independent host is a new service to run.

## Open owner questions

1. Approve minisign (option A) as the update gate, with offline signing by the owner?
2. Who holds the key media, and where are the two backups? Is a second person needed for the `next`
   key?
3. Accept that each release waits for the owner's signing step, or choose the weaker gated CI
   signing with a second reviewer?
4. Which release is T? The owner must sign T+1, so choose a moment when the owner is available.
5. Is a code-signing certificate (option B) wanted later for SmartScreen, and with what budget?
6. Where is the public key fingerprint published besides the repo (a second channel)?

## Sources

- https://crates.io/crates/minisign-verify (version, licence, size and dependency list read on
  2026-12-07 through the crates.io API)
- https://jedisct1.github.io/minisign/ (format, trusted comments, prehashed signatures)
- https://github.com/jedisct1/rust-minisign-verify (API; confirm at implementation that `verify`
  also checks the trusted-comment signature)
- https://learn.microsoft.com/en-us/windows/win32/api/wintrust/nf-wintrust-winverifytrust
- https://docs.sigstore.dev/ and https://docs.github.com/en/actions/security-for-github-actions/using-artifact-attestations
- https://cwe.mitre.org/data/definitions/494.html
- Repo: `src/camdeck-app/src/update/{mod,install,msi,helper,helper_win,url}.rs`,
  `.github/workflows/release.yml`, `scripts/release.ps1`, `docs/release.md`, `deny.toml`
