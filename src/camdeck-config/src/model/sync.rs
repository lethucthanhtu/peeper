//! `[sync]`: how Peeper treats the optional account (ADR-0051, ADR-0077). Local mode, with no
//! account and no traffic to the sync backend, is what a new install already is. Written only when
//! something is set, so a config that never used it is unchanged and an older Peeper simply ignores
//! the table.

use serde::{Deserialize, Deserializer, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// `[sync]`: the cloud-sync switch and the recovery mode picked at first sign-in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncConfig {
    /// "Turn off cloud sync completely": the sign-in is hidden and the sync client never contacts
    /// the backend, not even to restore a stored session at start.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cloud_off: bool,
    /// The Easy or Strict choice the user made on the sign-in form, with its time.
    /// Absent in files written before the choice existed: "no record".
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_choice"
    )]
    pub first_mode: Option<ModeChoice>,
    /// "Sync camera passwords" (ADR-0081): whether LAN camera passwords travel through the
    /// encrypted record sync. A device-local choice, on unless the user turns it off; it is never
    /// set from a server value or from the synced preferences.
    #[serde(skip_serializing_if = "is_on")]
    pub sync_passwords: bool,
}

impl Default for SyncConfig {
    fn default() -> SyncConfig {
        SyncConfig {
            cloud_off: false,
            first_mode: None,
            sync_passwords: true,
        }
    }
}

/// Serde: a switch that is on is the default and is not written.
fn is_on(on: &bool) -> bool {
    *on
}

impl SyncConfig {
    pub(crate) fn is_default(&self) -> bool {
        *self == SyncConfig::default()
    }
}

/// How a new Peeper account keeps its recovery code (ADR-0077).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RecoveryMode {
    /// The server keeps the recovery code.
    Easy,
    /// Only the user's devices hold the keys.
    Strict,
}

/// A recorded first-setup choice: the mode and when it was picked (UTC, RFC 3339).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeChoice {
    pub mode: RecoveryMode,
    pub chosen_at: String,
}

impl ModeChoice {
    pub fn new(mode: RecoveryMode, at: OffsetDateTime) -> ModeChoice {
        let utc = at.to_offset(time::UtcOffset::UTC);
        let chosen_at = utc.format(&Rfc3339).unwrap_or_default();
        ModeChoice { mode, chosen_at }
    }
}

/// A broken record loads as "no record" instead of failing the whole config.
fn lenient_choice<'de, D: Deserializer<'de>>(d: D) -> Result<Option<ModeChoice>, D::Error> {
    let raw = toml::Value::deserialize(d)?;
    let choice = raw
        .try_into::<ModeChoice>()
        .ok()
        .filter(|c| OffsetDateTime::parse(&c.chosen_at, &Rfc3339).is_ok());
    if choice.is_none() {
        tracing::warn!("ignoring an unreadable [sync] first_mode record");
    }
    Ok(choice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Config;
    use time::macros::datetime;

    #[test]
    fn cloud_sync_is_not_turned_off_by_default_and_the_switch_round_trips() {
        // A config written before `[sync]` existed loads with cloud sync available.
        let c: Config = toml::from_str("version = 1\n").unwrap();
        assert_eq!(c.sync, SyncConfig::default());
        assert!(!c.sync.cloud_off);
        // The default writes nothing, so the file stays as it was.
        let text = toml::to_string(&Config::default()).unwrap();
        assert!(
            !text.contains("[sync]") && !text.contains("cloud_off"),
            "{text}"
        );

        let mut c = Config::default();
        c.sync.cloud_off = true;
        let text = toml::to_string(&c).unwrap();
        assert!(
            text.contains("[sync]") && text.contains("cloud_off = true"),
            "{text}"
        );
        let back: Config = toml::from_str(&text).unwrap();
        assert!(back.sync.cloud_off);
        assert_eq!(
            back.version,
            crate::migrate::CURRENT,
            "the schema version is untouched"
        );
    }

    #[test]
    fn camera_passwords_sync_by_default_and_only_the_off_choice_is_written() {
        // No key, and no `[sync]` table at all: on.
        let c: Config = toml::from_str("version = 2\n[sync]\ncloud_off = true\n").unwrap();
        assert!(c.sync.sync_passwords, "a missing key means on");
        let c: Config = toml::from_str("version = 2\n").unwrap();
        assert!(c.sync.sync_passwords);
        // On is the default, so the file stays as it was.
        let text = toml::to_string(&Config::default()).unwrap();
        assert!(!text.contains("sync_passwords"), "{text}");
        assert!(SyncConfig::default().is_default());

        let mut c = Config::default();
        c.sync.sync_passwords = false;
        assert!(!c.sync.is_default());
        let text = toml::to_string(&c).unwrap();
        assert!(
            text.contains("[sync]") && text.contains("sync_passwords = false"),
            "{text}"
        );
        let back: Config = toml::from_str(&text).unwrap();
        assert!(!back.sync.sync_passwords);
    }

    #[test]
    fn a_sync_table_with_unknown_keys_still_loads() {
        let c: Config =
            toml::from_str("version = 2\n[sync]\ncloud_off = true\nfuture = 1\n").unwrap();
        assert!(c.sync.cloud_off);
        assert_eq!(
            c.sync.first_mode, None,
            "an old file has no recorded choice"
        );
    }

    #[test]
    fn the_first_mode_choice_round_trips_with_its_utc_time() {
        let at = datetime!(2026-12-14 09:30:00 +07:00);
        let mut c = Config::default();
        c.sync.first_mode = Some(ModeChoice::new(RecoveryMode::Easy, at));
        let text = toml::to_string(&c).unwrap();
        assert!(text.contains("mode = \"easy\""), "{text}");
        assert!(
            text.contains("2026-12-14T02:30:00Z"),
            "stored in UTC: {text}"
        );
        assert!(!text.contains("cloud_off"), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.sync, c.sync);

        let strict = ModeChoice::new(RecoveryMode::Strict, at);
        assert_eq!(strict.mode, RecoveryMode::Strict);
        assert_eq!(strict.chosen_at, "2026-12-14T02:30:00Z");
    }

    #[test]
    fn a_broken_choice_record_loads_as_no_record() {
        for bad in [
            "[sync.first_mode]\nmode = \"loose\"\nchosen_at = \"2026-12-14T02:30:00Z\"\n",
            "[sync.first_mode]\nmode = \"easy\"\nchosen_at = \"yesterday\"\n",
            "[sync]\nfirst_mode = 3\n",
            "[sync.first_mode]\nmode = \"easy\"\n",
            "[sync.first_mode]\nchosen_at = \"2026-12-14T02:30:00Z\"\n",
        ] {
            let c: Config = toml::from_str(&format!("version = 2\n{bad}")).unwrap();
            assert_eq!(c.sync.first_mode, None, "{bad}");
        }
    }
}

/// The cloud account a bridge camera belongs to: an account id of `bridge`. Never a credential.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameraAccount {
    /// The bridge id, such as `ezviz`.
    pub bridge: String,
    /// The account id the bridge gave the account.
    pub account_id: String,
}
