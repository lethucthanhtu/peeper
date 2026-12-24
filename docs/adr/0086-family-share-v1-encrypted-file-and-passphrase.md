# ADR-0086: Family share v1 is an encrypted file and a passphrase

- Status: Proposed 2026-12-24. The owner chose the scope on 2026-12-24 (decision 1 below). The
  details marked **(proposed)** are the author's and wait for the owner and for review.
- Date: 2026-12-24
- Narrows the first delivery of: [ADR-0066](0066-family-share-and-credential-sync.md). ADR-0066
  stays Accepted as the long-term design of a server-backed family. This ADR changes none of its
  decisions; it says what ships first and by which means.
- Builds on: [ADR-0051](0051-account-and-e2e-sync.md) (the crypto crate and the Argon2id recovery
  code), [ADR-0007](0007-secret-storage-keyring.md) (secret storage),
  [ADR-0081](0081-account-pull-all.md) and [ADR-0084](0084-reconcile-sync-state-per-account-and-camera.md)
  (g) (a LAN camera on another network needs a VPN; Peeper has no relay)

## Scope of this ADR

STATUS planned one ADR for two items: sign-in by email code, and family share. This ADR covers
**family share v1 only**. It leaves out:

- **Sign-in by email code.** It has its own decision. **ADR-0087 is reserved for it**, not this
  ADR (the map auto-scan setting takes ADR-0088). Nothing here depends on it, and the share file
  works with no Peeper account at all.
- **The server-backed family** of ADR-0066 (groups, invites, key wraps, signed logs, revocation by
  re-keying). It is not built, and this ADR does not build any part of it.
- **QR codes and any mobile entry.** Decided out of v1 (decision 1).
- **Cloud cameras** (EZVIZ, Imou). They use the vendor's own sharing (ADR-0066, "Vendor shared-device
  hints"). The file never carries them.
- **Sharing more than cameras:** presets, schedules, detection areas, the site map and the layout.
  These are a later file version.

## Context

The owner wants people in one household to open the same LAN cameras in their own Peeper without
retyping every address and password. ADR-0066 designs a family on the sync server. It is large: new
tables, an extra signature crate and an external security review before it ships. Its first
delivery is blocked on all of that, and on the legal to-do for server-held data
([legal-todo](../legal-todo.md)), which applies before anyone but the owner uses the server.

A file needs none of that. Peeper writes an encrypted file on one PC, the sharer hands it over with
the usual tools (a USB stick, a chat, an email), and the other PC reads it with a passphrase. No
server, no account, no data held by anyone but the two households.

Constraints:

- The source is public. Nothing in this ADR or its code may carry real addresses, passwords or
  personal data; tests use fake values only (AGENTS.md).
- Crypto comes only from the crates `camdeck-sync` already uses (ADR-0051). This ADR adds no
  crate (see open question 3 for the one possible exception).
- The sync crate stays pure: it does no I/O (ADR-0051).
- `needs_secret` and the credential store already model "a camera without its password"
  (`CameraConfig::needs_secret`, `SecretStore`).

## Decision

### Owner decisions (2026-12-24, final)

1. **Family share v1 is an encrypted file plus a passphrase, for LAN use, on desktop.** No QR code
   and no mobile entry in v1.

### What the file contains

The file holds a short list of **LAN cameras**, the ones whose provider is `lan`. For each camera:

| Field | Source | Note |
| --- | --- | --- |
| `name`, `group` | `CameraConfig` | Text, length capped, no control or bidi characters. |
| `preset` | `CameraConfig` | The brand preset key, for example `ezviz-h8c`. |
| `host`, `rtsp_port`, `onvif_port` | `CameraConfig` | The address as the sharer's Peeper uses it. |
| `username`, `main_path`, `sub_path` | `CameraConfig` | Optional. |
| `secret` | Credential store `lan/<uuid>` | Optional, see below. |

Beside the cameras the file has `schema`, a free `label` the sharer may type (for example "Home
cameras") and the creation time in UTC to the minute. It holds no camera id: an import makes a new
id, so two imports never collide and the sharer's ids are not copied. **(proposed)**

### The camera secret: included by choice

For a LAN camera the credential store entry `lan/<uuid>` is the secret Peeper uses to open the
stream. On most cameras that is the camera's own password. For a LAN camera with the `ezviz-h8c`
preset it is the 6-character verification code, and that code has **two jobs**: it is the `admin`
login of the camera (`docs/recon/ezviz-protocols.md` section 1.1, `docs/architecture.md`, presets
table) and it is the key of the camera's encrypted live and SD-card streams (`docs/recon/ezviz-protocols.md`,
bridge decryption). **Sharing the code shares both.** Whoever holds it can open the LAN stream and
can also decrypt that camera's cloud and SD recordings when they have a route to them (the vendor
account is still needed for the cloud route, which the file does not carry).

- The sharer ticks, per camera, **Include the camera password**. It is on by default for a camera
  that has a stored secret and off for one that has none, **except the `ezviz-h8c`, where it is
  off by default** until a real-device check shows that its code can be changed (S4). While that
  is unverified, the tick for an H8c carries the line: "Peeper has not verified that this code can
  be changed. Sharing it may be permanent." **(proposed; open question 1)**
- A camera shared without its secret imports as `needs_secret`, as a camera does today after a
  Studio import. The sharer then tells the recipient the password another way.
- Reason for including it: a family camera with no password is a camera the family cannot open,
  and sending a password in a second message is weaker than putting it inside the encrypted file.
  The passphrase and the LAN limit are what bound the risk. The sharer does not control what a
  recipient does with the file afterwards (see the threat model).
- The Peeper UI says on that screen: whoever opens the file gets the camera's own login. For an
  `ezviz-h8c` it says more: "This code also decrypts this camera's recordings."
- A second, view-only camera user makes a later revocation easier on cameras that support users.
  It does **not** apply to the `ezviz-h8c`: the repo documents one `admin` login with the
  verification code as its password and documents no other user, and a security review reported
  no view-only user on this model (not verified on a device). Treat the H8c as having one secret for everything.

### What the file never contains

Fixed, with the reason for each. A test checks this list against a config that holds every item
(S2).

| Never in the file | Why |
| --- | --- |
| Cloud camera entries (provider `bridge:*`) | Reaching them needs the vendor account, not the LAN. Sharing is the vendor's (ADR-0066). |
| Vendor account passwords and sign-in fields (EZVIZ account, password, region; Imou appId, appSecret) | They open the whole vendor account, not one camera. ADR-0066 section 5 and ADR-0083 keep them to the user's own devices. |
| Vendor tokens, sessions and refresh ids, `featureCode`, `apiDomain` | A session is worth more than a password (ADR-0085). Never leaves the device it belongs to. |
| The Peeper account session, device keys, the keyring, the recovery code | Whoever holds them reads the whole synced account (ADR-0051). |
| `device-key/...` entries, the verification code of a cloud camera | It decrypts a cloud stream and is useless without the vendor account the file does not carry. The `ezviz-h8c` LAN secret is the same kind of code, but it is stored as `lan/<uuid>` and is the camera's login, so it is the one case where the file may carry a decryption key (see above). |
| One-time codes: SMS and email codes, captcha answers, the Peeper email sign-in code | Short-lived by design; never persisted. |
| The MCP token and settings; notification, theme and window settings; recordings, snapshots, logs | Per user, per device. |

The mapper is an exact allow-list built from `CameraConfig` fields. It never takes a credential
reference from the file; it builds `lan/<uuid>` itself from the new camera's own id, exactly as
ADR-0066 section 3 does for `secret` records.

### What "LAN" means here

The file gives access to **cameras that are reachable from the importing PC by the address in the
file**. That is the same home network, or a VPN or Tailscale that the family already runs
(ADR-0084 (g)). Concretely:

- Peeper adds no relay, no tunnel, no port opening and no cloud path (ADR-0085 decision 4: no
  relay, ever, in the product).
- The file may travel by any channel. The cameras do not become reachable from the internet by
  being shared.
- The file records an address at export time. If the router hands the camera a new address, the
  imported camera fails like any camera whose address changed. A new file fixes it.
- On export, Peeper shows each host. A host outside the **no-warning list** gets a warning: "This
  camera is reachable from the internet. Whoever opens the file can try it." It warns; it does not
  block. **(proposed; open question 5)** The same list drives the import preview.
- **No-warning list (proposed).** IPv4: `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16` (RFC 1918),
  `100.64.0.0/10` (carrier-grade NAT space, which Tailscale uses), `169.254.0.0/16` (link-local) and
  `127.0.0.0/8` (loopback). IPv6: `fc00::/7` (unique local), `fe80::/10` (link-local) and `::1`.
  Names: `*.local`, `*.home.arpa` and `*.ts.net` (Tailscale MagicDNS), plus single-label names with
  no dot, which resolve only on the local network. Every other address or name warns. Tests in S2
  cover each range and its edges.

### File format v1 (proposed)

Binary, big-endian, no compression:

```text
offset  size  field
0       3     magic  b"PSH"
3       1     version (1)
4       4     m_kib  (Argon2id memory, u32)
8       4     t      (passes, u32)
12      4     p      (lanes, u32)
16      16    salt   (random)
32      24    nonce  (random, XChaCha20)
56      n+16  ciphertext || Poly1305 tag
```

- **KDF:** Argon2id, version 0x13, 32-byte output, no secret and no associated data. It is the
  same Argon2id call as `derive` in `src/camdeck-sync/src/recovery.rs`, but `derive` takes a
  `&RecoveryCode`, so S1 refactors it (or adds a sibling) to take `&[u8]`. The bytes are the
  "Argon2id input" defined under Passphrase.
- **Parameters written:** `KdfParams::DEFAULT` (64 MiB, 3 passes, 4 lanes; RFC 9106 second
  recommended set), stored in the header so they can be raised later.
- **Key:** `HKDF-SHA256(argon2 output, info = "peeper-share-file/v1 key")` gives the 32-byte AEAD
  key. The label keeps the key apart from every other use of Argon2id output in the crate.
- **AEAD:** XChaCha20-Poly1305, the cipher of record envelope v1 (`PSE`). The AAD is the whole
  56-byte header. Changing the version, the parameters, the salt or the nonce fails
  authentication.
- **Plaintext:** UTF-8 JSON, `{"schema":1,"label":...,"created":...,"cameras":[...]}`. The reader
  ignores unknown fields inside a known schema and never keeps them.
- **Where it lives:** a new module beside `recovery.rs` in `camdeck-sync` (pure crypto, no I/O).
  It reuses `KdfParams`, `CryptoError`, `random_bytes` and the Crockford encoder. The AEAD helper
  `aead_encrypt` is `pub(crate)` in `keyring.rs` and is reused as it is.
- **Extension:** `.peepershare`. Peeper registers no file association in v1; the file is opened
  from Settings. **(proposed; open question 6)**

### Passphrase

- **Peeper generates it by default:** 80 random bits as 16 Crockford base32 characters in four
  groups (`XXXX-XXXX-XXXX-XXXX`), the alphabet and grouping of the recovery code (ADR-0066's join
  code is a design only and does not exist yet). The reader accepts it in any case, with or without
  dashes and spaces, and with the Crockford confusable letters mapped. **(proposed)**
- **Recommended for v1: generated only** (open question 2). A typed passphrase has no entropy
  floor that Peeper can enforce: a length rule passes sixteen copies of one letter. If the owner
  picks the typed option, it needs at least 16 characters and at most 256 bytes, and Peeper
  refuses repeated characters (fewer than 6 distinct characters, or a run of 4 or more of one
  character) and simple sequences (`abcd`, `1234`, keyboard rows such as `qwer`). That is a
  filter against the worst cases, not a guarantee, and the UI must not call the result strong.
- **Argon2id input (proposed).** Exactly one rule, so the exporter and the importer cannot
  disagree. After the optional NFC step (open question 3, only if typed passphrases are allowed)
  and trimming of leading and trailing whitespace, the importer tries to parse the text as a
  generated code. If it parses, the input is the **10 decoded bytes** of the code. If it does not,
  the input is the trimmed text as UTF-8 bytes. At export, a typed passphrase that *parses as a
  generated code* is refused, because the importer would read it as 10 bytes instead of its text
  and the file would not open. A generated code always exports as its 10 bytes.
- **Why not weaker:** a stolen file is an offline guessing target, so the passphrase carries the
  security. 80 random bits do not fall to guessing at 64 MiB per try.
- **Passing it on separately.** The export screen shows the passphrase once, with Copy, and says:
  "Send the file and the passphrase by different routes, for example the file in a chat and the
  passphrase read out loud." Peeper never writes the passphrase to disk, to a log, to the config or
  into the file name. Closing the screen loses it; export again makes a new salt and, by default, a
  new passphrase.
- In memory the passphrase, the Argon2id output and the AEAD key sit in `Zeroizing` buffers.
  `aead_decrypt` returns a plain `Vec` (`keyring.rs`), so S1 moves the plaintext into a
  `Zeroizing` buffer straight away; wiping is best effort, since the allocator and the JSON parser
  can leave copies. Camera secrets sit in `SecretValue`, which prints `<redacted>`
  (`record_sync/secret.rs`).

### Import

The order matters, so the cheap and unauthenticated checks come before the expensive one:

1. **Size.** Refuse a file over 1 MiB before reading it, and read at most that many bytes plus one
   so a file that grows, or a special file, cannot pass the check.
2. **Header.** Magic must be `PSH`, else `BadFormat` and "This is not a valid Peeper share file".
   Any version other than 1 returns `UnsupportedVersion(v)` (as `RecoveryRecipient::from_bytes`
   does) and runs no KDF. The UI shows "This file was made by a newer Peeper. Update Peeper to open
   it" for a version above 1, and "This share file version is not supported" for version 0.
3. **KDF bounds.** `KdfParams::validate`: below `FLOOR` is `WeakKdf`, above `CEILING` (256 MiB, 10
   passes, 16 lanes) is `BadFormat`. Both refuse before Argon2id allocates anything.
4. **Derive and open.** Argon2id on a worker thread with an "Opening the file" state, one run at a
   time. A wrong passphrase, a changed byte in the salt, nonce, body or tag, and a file cut inside
   the ciphertext (still at least 72 bytes: the 56-byte header plus the 16-byte tag) all fail the
   tag, and the UI shows one message: "Wrong passphrase, or the file is damaged." It must not tell
   them apart. A file shorter than 72 bytes never reaches this step: it is `BadFormat` and shows
   "This is not a valid Peeper share file".
   A file within the ceiling can still cost up to 256 MiB and some seconds once; the user starts
   each run and none runs in the background.
5. **Parse and validate the payload.** The payload is authenticated but **not trusted**: whoever
   sends a file knows the passphrase, so a hostile sender can craft a valid file. Limits: at most
   64 cameras; `name` and `group` pass `label_ok` (at most 256 bytes, no control or bidi
   characters); every other text field is at most 512 bytes (`MAX_TEXT`) with no control
   characters. `label_ok` is `pub(super)` inside `record_sync` and `mapper::text_ok` checks length
   only, so the import code adds the `char::is_control` check itself and S2 shares or widens
   `label_ok` instead of copying its bidi list; a secret is at most 2048 bytes (`MAX_VALUE_BYTES`); `host` is a bare host name or IP
   with no scheme, user information, path, whitespace or control character (the LAN URL builder
   in `camdeck-lan/src/presets.rs` refuses only `@ / ? #`, so the importer adds the rest); ports 1 to 65535; `main_path` and `sub_path` with no
   credential-style query (`user=`, `password=`, `token=`, ADR-0066 address pinning); a known
   `preset`; a schema above this build's refuses the whole file. A row that fails is listed as
   **Not imported**, with its reason, and does not stop the others.
6. **Preview, then Confirm.** Nothing is written before the user confirms. The preview lists every
   camera with name, host and ports, and whether a password is included. A host that is not a
   private, link-local or `.local` address gets the same warning as at export. The user may untick
   rows. Names and groups are shown as untrusted text.
7. **Write.** Secrets to the credential store first, then `config.toml` through the existing atomic
   save. If the config save fails, the secrets just written are removed. If the credential store is
   unavailable, the camera imports as `needs_secret` and the result says so, as for a typed
   camera today.

**Duplicates.** Two cameras are the same camera when the login fingerprint **and** `main_path`
**and** `sub_path` all match. `record_sync::secret::fingerprint` covers provider, preset, host,
ports and user name only (`secret.rs`), because it names a *login*; it leaves the stream paths out,
so on its own it would treat channels 2 to n of one recorder (same host, same user, other paths)
as copies of channel 1 and skip them. A matching camera is shown as **Already added** and is left
alone: Import never changes an existing camera's settings and never replaces its password
(ADR-0066: the member's own stored secret wins). When the file's secret differs, the row offers
**Replace the saved password**, off by default; that is how a sharer who changed a password
re-shares. One login has one password, so Replace applies to **every camera on this PC with that
login fingerprint**, not just the matching row, and the preview says how many. A camera with the
same host and ports but another user name is a different login and imports as new. Every new
camera gets a fresh id. **(proposed)**

**After the import.** An imported camera is an ordinary camera. If the recipient signs in to sync
with `sync_passwords` on, it and its password sync to the recipient's own devices by the existing
rules (ADR-0081); on an Easy account the sync operator can then read the password. The import
screen says so when sync is on.

**Logging.** The log records counts and the outcome (`share import: 3 imported, 1 already added, 0
refused`), never names, hosts, passwords or the passphrase.

### No revocation

A share cannot be revoked. The file is a bearer: whoever has the file and the passphrase has the
cameras' logins, and Peeper cannot reach into someone else's PC to remove them. An expiry date
inside the file would bind only an unmodified Peeper, so it would give false comfort and is not
added.

What the owner does instead:

1. **Change the camera password** on the camera, then update it in Peeper. That is the only real
   revocation. For an `ezviz-h8c` the password is the verification code. **Unverified:** nothing
   in this repo shows that the code can be changed in the EZVIZ app, or what changing it does to
   encrypted recordings, so this ADR does not promise that remedy for the H8c. The user guide must
   say so until a real-device check (S4) shows it works. If it cannot be changed, a shared H8c
   code cannot be taken back at all.
2. **Share again** with a new file for the people who stay. Duplicate handling lets them replace the
   saved password.
3. **Use a second camera user** for the family where the camera supports users, so revoking one
   person's route does not lock out the owner. Peeper only suggests this. It does not exist on
   the `ezviz-h8c` (see above).
4. **A reminder card (proposed).** Peeper keeps a small local record of each export: the camera
   ids that had a password in the file and the date, with no secrets. After an export, and when a
   password is later changed, it shows: "The password of *Gate* was shared on 2026-12-24. Change it
   on the camera if someone should lose access." Peeper only reminds; it never changes camera
   passwords (ADR-0066 section 6).

### Threat model (proposed)

| Threat | What the design does | What remains |
| --- | --- | --- |
| File intercepted, passphrase not | AEAD under an Argon2id key; 80 random bits by default. | A typed passphrase, if allowed, can be guessed offline and has no entropy floor. Hence the recommendation: generated only. |
| File and passphrase intercepted together (same channel) | The UI tells the sharer to use two routes. | If both leak, the cameras' logins leak. Only a password change helps. |
| Hostile file sent to the user (phishing, crafted) | Authenticated, but treated as untrusted: caps, host and path checks, a preview with Confirm, no overwrite, fresh ids, no auto-open. | The user may still confirm a camera that points at a host they do not know. The preview shows the host, and a public host gets a warning. |
| Hostile file as a resource attack | Size cap before reading; KDF bounds before any allocation; no compression; typed payload with caps. | One run within the ceiling costs up to 256 MiB and some seconds, started by the user. |
| Tampering, downgrade of KDF cost, version change | The header is the AAD; a cheaper `m_kib` derives another key and fails the tag. | None found. |
| Imported camera redirects the user's secrets | Import uses only the file's own secret for that camera. It sends none of the user's credentials. | The camera host receives the file's own password, which the sender chose. |
| Passphrase seen on screen or in the clipboard | Shown once; never stored; wiped from memory on a best-effort basis. Copy exists on purpose. | A clipboard manager may keep it. Open question 2 notes auto-clear as a later step. |
| Recipient's PC compromised | None specific. Same as any saved camera password (DPAPI, ADR-0007). | Same-user threats are out of scope (SECURITY.md). |
| Recipient's sync forwards the password to the recipient's server | The import screen warns when sync is on. | Easy accounts expose it to the sync operator (ADR-0081). |
| Recipient shares onward: exports the imported cameras again, or copies the file | None technical. An imported camera is an ordinary camera and can be exported like any other; the file is a bearer. Peeper shows the reminder card to whoever exports again, which helps that person remember to change the password, not the original sharer. | The original sharer cannot see or stop it. The only control is who gets the file and passphrase, and a password change. |
| Sender regrets | None possible. | See "No revocation". |

## Slices and acceptance tests

Each slice ends green on lint, typecheck and the full test suite (AGENTS.md). Each behaviour
change ships with tests. Fake values only.

**S1. Format and crypto (`camdeck-sync`, no I/O).** Seal and open with a passphrase; passphrase
generator and parser.
- A known-answer test with a fixed salt and nonce pins the bytes of one file.
- Round trip returns the same plaintext. A wrong passphrase, and a flipped byte in the salt, the
  nonce, the body or the tag, each return `WrongKey`. So does a change of `m_kib`, `t` or `p` to
  another value inside `FLOOR..=CEILING` (the header is the AAD, and the key changes too).
- A flipped magic returns `BadFormat`. Any version byte other than 1 (0, 2, 255) returns
  `UnsupportedVersion`. A parameter changed to a value outside the bounds returns `WeakKdf` (below
  `FLOOR`) or `BadFormat` (above `CEILING`), before Argon2id runs (`KdfParams::validate`). An empty
  input and a file shorter than 72 bytes return `BadFormat`. A file of 72 bytes or more cut inside
  the ciphertext returns `WrongKey`, and the UI shows the same message as a wrong passphrase.
- Version 2 returns `UnsupportedVersion` and runs no Argon2id (the test counts calls).
- `m_kib` of `CEILING + 1` returns `BadFormat` in under a second with no large allocation. A
  below-floor `t` returns `WeakKdf`.
- Argon2id input: a generated code and the same code typed in lower case, with spaces or without
  dashes derive the same key; a typed phrase that parses as a code is refused at export; a typed
  phrase that does not parse is used as its trimmed UTF-8 bytes.
- The generator gives 16 characters in four groups; the parser accepts lower case, no dashes, and
  the confusable letters; a 15-character or 17-character input fails. If typed passphrases are
  allowed: sixteen copies of one letter, `abcdabcdabcdabcd`, `1234567812345678` and
  `qwertyuiopasdfgh` are refused.
- `Debug` of the passphrase and key types prints no secret.

**S2. Payload and import plan (`camdeck-app`, no UI).** Build from `Config` plus the secret store;
plan an import against a `Config`.
- **Never-contains test:** a config with a bridge camera, a `bridge-login` secret, a `device-key`
  secret, the Peeper session and an MCP token produces a file whose decrypted JSON holds none of
  them, and holds the LAN camera and, when ticked, its secret.
- A plan marks a camera whose fingerprint, `main_path` and `sub_path` all match as **Already
  added** and leaves it unchanged, including its password; **Replace the saved password** applies
  only when ticked, and then to every camera with that login.
- **Multi-channel recorder:** a file with three cameras that share host, ports and user name but
  have different stream paths imports as three new cameras into an empty config. Importing it
  again gives three **Already added**. Into a config that holds channel 1 only it gives one
  **Already added** and two new. A Replace on the shared login updates the password of all
  matching cameras.
- A host with a space, a tab, a newline or another control character is refused.
- Public-host warning: no warning for `10.1.2.3`, `172.16.0.1`, `172.31.255.254`, `192.168.1.10`,
  `100.64.0.1`, `100.127.255.254`, `169.254.1.1`, `127.0.0.1`, `fd12::1`, `fe80::1`, `::1`,
  `cam.local`, `nas.home.arpa`, `host.tail1234.ts.net` and `cam1`; a warning for `8.8.8.8`,
  `172.32.0.1`, `100.128.0.1`, `192.169.0.1`, `2001:db8::1` and `cam.example.com`.
- Rows fail with a reason for: a `bridge:` provider, a host with a scheme or user information, port
  0, a text over 512 bytes, a control or bidi character, a path with `password=`, an unknown
  preset, a secret over 2048 bytes, a 65th camera. The other rows still import.
- Every imported camera gets a fresh id; two imports of one file give two different sets.
- A failing config save removes the secrets just written. An unavailable store imports with
  `needs_secret` set.
- Parser corpus tests, not a fuzz target (proptest is not in the repo, and `fuzz/Cargo.toml` keeps
  `camdeck-sync` and `camdeck-app` out of the fuzz build on purpose). Two `tests/parser_corpus.rs`
  files, in the pattern the other crates use: one in `camdeck-sync` runs random and mutated bytes
  through the header check and the KDF bounds; one in `camdeck-app` runs random and mutated JSON
  through the payload parse and the import plan. Both must never panic. Neither runs Argon2id,
  which is too slow per input. If the owner later wants a real fuzz target, the payload types and
  plan must first move to a crate the fuzz workspace already depends on.

**S3. Export screen.** Settings page **Family share**, **Share cameras**: LAN cameras with a tick
and a secret choice, a cloud camera greyed with "Share it in the vendor's app", the passphrase shown
once, a save dialog, the reminder record. English and Vietnamese strings through the typed
catalogue (ADR-0014).
- The page works signed out and with no network.
- The passphrase is not on disk after the screen closes (a test scans the data folder and the log).
- A public host shows the warning; a private one does not.
- An imported camera is listed for export like any other, with the reminder card.

**S4. Import screen and the real-device check.** Settings **Import a share file**: file picker,
passphrase field, working state, preview with untick and Replace, Confirm, result.
- The wrong-passphrase and damaged-file cases show the one message; a newer file shows the update
  message.
- The preview shows the warning for a public host and none for a private one.
- Real-path check on two PCs, reported as "checked on real devices" with the devices and the
  version (docs/CRITICAL.md rule 3): PC 1 exports two LAN cameras with passwords; PC 2 on the same
  network imports; both cameras open live view; PC 1 then changes a camera password and exports
  again; PC 2 imports, ticks Replace, and the camera opens. This is not a critical feature, but the
  release gate (ADR-0080) asks for the same evidence kind.
- **H8c code change (owner-attended; needs the owner's own `ezviz-h8c` and the EZVIZ app, so an
  agent cannot run it).** The check tries to change the verification code in the EZVIZ app, then
  records: whether it can be changed, whether the LAN stream opens with the new code, and whether
  the old code stops working. It also records what happens to encrypted recordings. Until this
  check is done, an H8c is shared with its password off by default and the warning line above. If
  the code **cannot** be changed, the product says so on the H8c export screen and in the user
  guide: "This code cannot be changed, so sharing it cannot be undone. Share it only with people
  you trust with this camera for good." It does not offer a revocation tip for the H8c. If it
  **can**, the H8c default becomes the same as other cameras (a follow-up edit to this ADR).

**S5. Docs.** `docs/user-guide.md` (how to share, how to pass the passphrase, what to do when
someone should lose access), `docs/features.md` (the Family share row), STATUS. `PRIVACY.md` needs
no change: Peeper sends nothing to any server for this feature (S3 test: no network call during
export or import).

## Consequences

- Family share can ship without the sync server, an account, a new crate or the external review
  that ADR-0066 needs. It also does not wait on the legal to-do, because no server holds the data.
- The cost is manual: the sharer sends a file, and sends it again after a change. There is no live
  update, no recipient list and no revocation.
- The file is a second place where camera secrets exist in encrypted form, outside the credential
  store. Its safety is the passphrase. A generated passphrase makes that strong; a typed one
  would not be, which is why generated only is recommended.
- The format is versioned, so a later file can carry presets, areas and the map with a new
  `schema` and a new `version` while old builds say "newer Peeper".
- Mobile cannot import. A family member on a phone waits for a later decision.
- ADR-0066 remains the target. A later move to the server-backed family can reuse the address
  validation and the duplicate rule written here.

## Open questions

Each has a recommended answer; the owner answers "1A 2A".

1. **Include camera passwords by default?**
   - A (recommended): included by default per camera when a secret is stored, with the warning
     line, but **off by default for `ezviz-h8c`** until it is verified that its code can be
     changed (S4, owner-attended). The H8c line also says the code decrypts that camera's
     recordings.
   - B: off by default for every camera, the sharer ticks. Safer, but the common case needs an extra step and a
     password sent by another message.
2. **Passphrase: generated only, or typed too?**
   - A (recommended): generated only. Strongest and simplest; no entropy rules to get wrong. The
     sharer cannot pick a memorable one.
   - B: typed allowed from 16 characters, with the filter against repeats and sequences. It has
     no entropy floor, so a determined guesser of a weak phrase can still win offline.
   - Later, either way: clear the clipboard 60 seconds after Copy.
3. **Unicode normalisation of a typed passphrase.** Only matters if 2B (a Vietnamese phrase typed
   on two keyboards can differ byte by byte).
   - A (recommended if 2B): normalise to NFC with `unicode-normalization`, already in `Cargo.lock`
     as a transitive crate. Making it a direct dependency of `camdeck-sync` is a dependency change
     and an owner gate.
   - B (and the answer under 2A): no normalisation; nothing to decide.
4. **Share more than cameras in v1** (preset names and schedules, areas, the map)?
   - A (recommended): no. v1 is cameras, groups and secrets. A later `schema` adds the rest.
   - B: add preset names and schedules now. More value, a bigger payload to validate and test.
5. **A host outside the no-warning list (private, Tailscale, link-local, local names) on export and import.**
   - A (recommended): warn and allow.
   - B: refuse to export it.
6. **File extension and association.**
   - A (recommended): `.peepershare`, opened from Settings, no association in v1.
   - B: register the extension so a double-click opens Import. Needs installer work.
7. **The local export record behind the reminder card.**
   - A (recommended): keep it, local only, no secrets, deletable from Settings.
   - B: no record; show the reminder only at export time.

## Alternatives rejected

- **The server-backed family of ADR-0066 as v1.** Right as a destination, but it needs the
  Ed25519 crate, a security review, new tables and the legal to-do. Not a first step.
- **A QR code or a link carrying the cameras.** The owner left it out of v1. A QR also cannot hold
  a passphrase-protected payload of several cameras without a chunking scheme.
- **Mobile import.** Left out by the owner; the mobile crates have no account or key step yet
  (ADR-0066 section 8).
- **A passphrase-less file, or a key in the file name or the file.** The file would be a plain
  password list.
- **Sealing the file to a recipient's public key** (as ADR-0066 wraps keys). It needs a key
  exchange before the first share, which is the setup the file is meant to avoid.
- **Including cloud cameras and their sign-ins.** It would copy vendor accounts or sessions to
  people the vendor never approved (ADR-0066, ADR-0085).
- **An expiry date in the file.** Only an unmodified Peeper would honour it.
- **A weaker KDF for speed, or PBKDF2.** The repo already has Argon2id with a tested floor and
  ceiling; a passphrase file is the case where cost matters most.
- **A zip or a compressed payload.** Adds a decompression-size attack and saves nothing at this
  size.
- **An online share endpoint or a relay.** No relay, ever (ADR-0085 decision 4).
