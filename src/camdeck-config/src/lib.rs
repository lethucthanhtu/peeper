//! CamDeck configuration: DataDir, config.toml, secrets and the EZVIZ Studio importer.
#![forbid(unsafe_code)]

pub mod areas;
pub mod atomic;
mod fresh_install;
pub mod import;
pub mod import_done;
#[cfg(windows)]
pub mod keyring_store;
pub mod map_placement;
pub mod migrate;
pub mod model;
pub mod paths;
pub mod store;
