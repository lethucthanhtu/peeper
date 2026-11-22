# ADR-0008: Config and layout as versioned TOML in %APPDATA%\CamDeck

- Status: accepted
- Date: 2026-11-22

## Context

CamDeck needs camera definitions, a layout and a few settings. They should be readable, editable by hand, and quick to load at start-up. Studio spreads its state over INI, XML and sqlite files ([ezviz-studio-inspection §4]).

## Considered options

1. TOML (`config.toml`, `layout.toml`) with `version = 1`.
2. JSON.
3. sqlite.

## Decision outcome

Option 1:

- Two files, so that frequent layout saves do not rewrite the camera config.
- Saves are atomic (temp file + `ReplaceFileW`).
- Location: `%APPDATA%\CamDeck`. The owner's rule is that runtime data stays there, including logs and bridge data dirs, unless the owner decides otherwise.
- `CAMDECK_HOME` overrides the location for tests and portable runs.
- The exe location is chosen by the user (an E: path suits it) and holds no state.
- Brand presets are compiled-in TOML data, not code ([prior-art-and-bridge-protocol §1.3]).
- **Migration.** Load reads `version` first and runs a chain of `migrate_vN_to_vN+1` functions. A file newer than the app opens read-only with a banner.
- **Corrupt file.** A file that fails to parse is renamed to `<name>.bak-<timestamp>` (last 3 kept), defaults load, and a banner shows the backup path. Nothing is silently overwritten.
- **Single instance.** Named mutex `Local\CamDeck-<first 16 hex of sha256(canonical CAMDECK_HOME)>`; a second start activates the first window and exits.

## Consequences

- Good: human-readable, easy to diff, and very cheap to parse at cold start.
- Bad: no concurrent writers. CamDeck runs as a single instance (a named mutex) to avoid that.

## Sources

[ezviz-studio-inspection §4], [prior-art-and-bridge-protocol §1.3].
