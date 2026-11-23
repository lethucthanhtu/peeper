# ADR-0007: Secrets in Windows Credential Manager via keyring

- Status: accepted (amended 2026-11-23: LAN secrets are optional)
- Date: 2026-11-22

## Context

Camera secrets and future bridge tokens must never appear in config, logs or commits (AGENTS.md). The camera secrets are the EZVIZ 6-character verification code and the Dahua safety code. Studio stores keys in `LocalConfig.xml` ([ezviz-studio-inspection §4]).

## Considered options

1. The `keyring` crate → Windows Credential Manager (DPAPI-protected).
2. A DPAPI-encrypted blob in the config folder.
3. Plain config (rejected outright).

## Decision outcome

Option 1 ([rust-stack "Secrets"]):

- The `SecretStore` trait, `SecretError { NotFound, Unavailable, TooLarge }`, `RtspAuth` and `AuthSecret { Ref, Ephemeral }` live in `camdeck-core`, so media, lan and the bridge host resolve secrets without depending on config. `InMemorySecretStore` (core feature `test-support`) is the test double and can simulate an unavailable store.
- `KeyringSecretStore` (in `camdeck-config`) is the only production implementation. Target name `camdeck/<credentialRef>`, where `credentialRef` is `lan/<uuid>` or `bridge/<bridgeId>/<accountId>/<name>`. One entry per credential key; no JSON blobs.
- A secret over 2560 bytes (`CRED_MAX_CREDENTIAL_BLOB_SIZE`) is rejected with `TooLarge`, never truncated.
- **Credential Manager unavailable:** the stream fails with `SecretStoreUnavailable` (retried every 60 s); the user may enter the secret for the current session only (`AuthSecret::Ephemeral`, memory only). Adding a camera saves it without a secret and marks it "needs password". CamDeck never falls back to a file.
- The username is not a secret. It is stored in config and passed next to the secret reference (`RtspAuth.username`).
- All writes are serialized through one mutex (keyring issue #20).
- Secrets travel as `SecretString`, which prints redacted in Debug and is zeroized on drop.
- URLs never carry userinfo.
- Bridges receive secrets only as `{"secret": …}` ([prior-art-and-bridge-protocol §2.8]).
- The Studio importer never reads files that contain secrets.

## Consequences

- Good: the OS manages the secrets per user, and they survive a reinstall. Nothing secret is stored in `<DataDir>`.
- Bad: Credential Manager entries do not follow a config copied to another PC, so the user must re-enter the codes.

## Amendment 2026-11-23: LAN secrets are optional

Some LAN cameras have no password. A LAN camera therefore may have no stored secret:

- A missing `lan/<uuid>` secret is not an error. The RTSP stream and ONVIF calls connect without credentials (no `Authorization` header, no WS-Security token).
- If the camera answers 401/403, the result is the existing `Error::Auth { user_action: true }` and the tile asks for the password ("Nhập lại mật khẩu").
- Adding a camera with an empty password field stores nothing and does not mark it "needs password". The field is labelled optional with the hint "Để trống nếu camera không đặt mật khẩu."
- Editing a camera never deletes a stored secret. Only the explicit "Xoá mật khẩu đã lưu" action in the edit dialog does.
- Bridge credentials (`bridge/...`) still require their secret; a missing one is `Error::Auth { user_action: true }`.
- Redaction and the no-secret-in-logs rules are unchanged.

## Sources

[rust-stack "Secrets"], [prior-art-and-bridge-protocol §2.8], [ezviz-studio-inspection §4].
