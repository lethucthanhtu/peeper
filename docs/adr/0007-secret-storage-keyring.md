# ADR-0007: Secrets in Windows Credential Manager via keyring

- Status: accepted
- Date: 2026-11-22

## Context

Camera secrets and future bridge tokens must never appear in config, logs or commits (AGENTS.md). The camera secrets are the EZVIZ 6-character verification code and the Dahua safety code. Studio stores keys in `LocalConfig.xml` ([ezviz-studio-inspection §4]).

## Considered options

1. The `keyring` crate → Windows Credential Manager (DPAPI-protected).
2. A DPAPI-encrypted blob in the config folder.
3. Plain config (rejected outright).

## Decision outcome

Option 1 ([rust-stack "Secrets"]):

- Entries use service `camdeck`. The user field is the `CredentialRef`: `lan:<uuid>` or `bridge/<bridgeId>/<accountId>[/<ref>]`.
- All writes are serialized through one mutex (keyring issue #20).
- Secrets travel as `SecretString`, which prints redacted in Debug and is zeroized on drop.
- URLs never carry userinfo.
- Bridges receive secrets only as `{"secret": …}` ([prior-art-and-bridge-protocol §2.8]).
- The Studio importer never reads files that contain secrets.

## Consequences

- Good: the OS manages the secrets per user, and they survive a reinstall. Nothing secret is stored in `%APPDATA%\CamDeck`.
- Bad: Credential Manager entries do not follow a config copied to another PC, so the user must re-enter the codes.

## Sources

[rust-stack "Secrets"], [prior-art-and-bridge-protocol §2.8], [ezviz-studio-inspection §4].
