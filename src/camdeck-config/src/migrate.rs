//! Config schema migrations.
//!
//! Each file carries `version`. Load runs the chain `migrate_v1_to_v2`, … up to [`CURRENT`]
//! (arch §6.1). A missing `version` means [`CURRENT`].

/// Current on-disk schema version for `config.toml` and `layout.toml`.
///
/// Keep migration steps below strictly additive and ordered (`v1 -> v2`, then future
/// `v2 -> v3`, e.g. for sync) so later lanes can append their own step without rewriting v1 -> v2.
pub const CURRENT: u32 = 2;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum MigrateError {
    /// Written by a newer CamDeck; the file opens read-only.
    #[error("file version {0} is newer than this app supports ({CURRENT})")]
    Newer(u32),
    /// `version` is not a non-negative integer.
    #[error("file version is not a valid number")]
    InvalidVersion,
}

/// Reads `version` from a parsed table.
pub fn version_of(value: &toml::Table) -> Result<u32, MigrateError> {
    match value.get("version") {
        None => Ok(CURRENT),
        Some(toml::Value::Integer(v)) => {
            u32::try_from(*v).map_err(|_| MigrateError::InvalidVersion)
        }
        Some(_) => Err(MigrateError::InvalidVersion),
    }
}

/// Step v1 -> v2 (ADR-0060 addendum: 2D area sketch map layout).
///
/// Minimal version bump only: all v1 keys (`camera`, `areas`, `ui`, `pages`, etc.) remain valid
/// unchanged, while the optional v2 `areas[*].map_rect` and `map_cameras` fields default to
/// deterministic auto-layout when absent.
fn migrate_v1_to_v2(mut value: toml::Table) -> toml::Table {
    value.insert("version".into(), toml::Value::Integer(2));
    value
}

pub fn migrate(mut value: toml::Table) -> Result<toml::Table, MigrateError> {
    let version = version_of(&value)?;
    if version > CURRENT {
        return Err(MigrateError::Newer(version));
    }
    // Sequential migration chain: add future steps (e.g. `if version <= 2 { ... }`) below.
    if version <= 1 {
        value = migrate_v1_to_v2(value);
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_passes_v1_migrates_and_newer_is_reported() {
        let v1: toml::Table = toml::from_str("version = 1\nx = 2").unwrap();
        let migrated = migrate(v1).unwrap();
        assert_eq!(migrated.get("version"), Some(&toml::Value::Integer(2)));
        assert_eq!(migrated.get("x"), Some(&toml::Value::Integer(2)));

        let v2: toml::Table = toml::from_str("version = 2\nx = 2").unwrap();
        assert_eq!(migrate(v2.clone()).unwrap(), v2);

        let missing: toml::Table = toml::from_str("x = 2").unwrap();
        assert_eq!(migrate(missing.clone()).unwrap(), missing);

        let v3: toml::Table = toml::from_str("version = 3").unwrap();
        assert_eq!(migrate(v3).unwrap_err(), MigrateError::Newer(3));

        let v99: toml::Table = toml::from_str("version = 99").unwrap();
        assert_eq!(migrate(v99).unwrap_err(), MigrateError::Newer(99));

        let bad: toml::Table = toml::from_str("version = \"one\"").unwrap();
        assert_eq!(migrate(bad).unwrap_err(), MigrateError::InvalidVersion);
    }
}
