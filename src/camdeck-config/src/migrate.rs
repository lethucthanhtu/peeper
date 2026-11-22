//! Owner: T6. Config schema migrations.
//!
//! Each file carries `version`. Load runs the chain `migrate_v1_to_v2`, … up to [`CURRENT`]
//! (arch §6.1). v1 has no steps. A missing `version` means [`CURRENT`].

pub const CURRENT: u32 = 1;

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

pub fn migrate(value: toml::Table) -> Result<toml::Table, MigrateError> {
    let version = version_of(&value)?;
    if version > CURRENT {
        return Err(MigrateError::Newer(version));
    }
    // v1 has no migration steps; future steps match on `version` here.
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_passes_and_newer_is_reported() {
        let v1: toml::Table = toml::from_str("version = 1\nx = 2").unwrap();
        assert_eq!(migrate(v1.clone()).unwrap(), v1);
        let missing: toml::Table = toml::from_str("x = 2").unwrap();
        assert!(migrate(missing).is_ok());
        let v99: toml::Table = toml::from_str("version = 99").unwrap();
        assert_eq!(migrate(v99).unwrap_err(), MigrateError::Newer(99));
        let bad: toml::Table = toml::from_str("version = \"one\"").unwrap();
        assert_eq!(migrate(bad).unwrap_err(), MigrateError::InvalidVersion);
    }
}
