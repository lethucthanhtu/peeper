//! The bridge sign-in kind of a `secret` record (ADR-0083): what a person typed to sign in to a
//! cloud account, so another device of theirs can sign in to it once by itself.
//!
//! Only the fields a fresh sign-in needs leave the device: EZVIZ `account`, `password` and
//! `region`; Imou `appId` and `appSecret`. Session and token fields, one-time codes and the
//! per-install identity never do; a field not on the list is dropped when a payload is read,
//! on the pushing and on the pulling side alike. Values sit in [`SecretValue`]s: `Debug` prints
//! none of them and they are wiped when dropped. Older builds cannot read this payload and skip it.

use std::collections::BTreeMap;
use std::fmt;

use camdeck_config::model::Config;
use camdeck_core::ids::CredentialRef;
use serde::de::{IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use super::secret::{SCHEMA, SecretKind, SecretValue};

/// Local id prefix of a sign-in record: `bridge-login:<bridge>:<account id>`.
pub const ID_PREFIX: &str = "bridge-login:";

/// Longest bridge id, account id or label a payload may carry, in bytes.
const MAX_NAME: usize = 256;

/// The sign-in fields each bridge may sync. A field on no list is skipped unread, never kept.
const ALLOWED: &[(&str, &[&str])] = &[
    ("ezviz", &["account", "password", "region"]),
    ("imou", &["appId", "appSecret"]),
];

/// The sign-in fields `bridge` may sync; empty for a bridge without synced sign-ins.
pub fn allowed_fields(bridge: &str) -> &'static [&'static str] {
    ALLOWED
        .iter()
        .find(|(b, _)| *b == bridge)
        .map_or(&[], |(_, fields)| fields)
}

/// Whether some bridge may sync a field called `name`.
fn any_allowed(name: &str) -> bool {
    ALLOWED.iter().any(|(_, fields)| fields.contains(&name))
}

/// The local id of the sign-in of `account` on `bridge`.
pub fn local_id(bridge: &str, account: &str) -> String {
    format!("{ID_PREFIX}{bridge}:{account}")
}

/// Where this device keeps one synced sign-in field: `bridge-login/<bridge>/<account>/<field>`.
pub fn login_ref(bridge: &str, account: &str, field: &str) -> CredentialRef {
    CredentialRef::new(format!("bridge-login/{bridge}/{account}/{field}"))
}

/// Whether `s` can name a bridge, account or field inside a credential ref.
pub(super) fn name_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_NAME && !s.contains('/') && !s.chars().any(char::is_control)
}

/// Whether `s` can be shown as an account label: short, with no control or bidi-override
/// character that could make it look like another account.
pub(super) fn label_ok(s: &str) -> bool {
    s.len() <= MAX_NAME
        && !s.chars().any(|c| {
            c.is_control() || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

/// A sign-in as it syncs.
#[derive(Debug, Serialize, Deserialize)]
pub struct BridgeLoginPayload {
    pub schema: u32,
    pub kind: SecretKind,
    /// The bridge id, such as `ezviz`.
    pub bridge: String,
    /// The account id the bridge gave this sign-in.
    pub account: String,
    /// The name the account is shown with. Not secret.
    pub label: String,
    /// Random per device, as in the camera password payload.
    pub salt: String,
    /// The allowed sign-in fields; see [`allowed_fields`].
    #[serde(deserialize_with = "allowed_only")]
    pub fields: BTreeMap<String, SecretValue>,
}

impl BridgeLoginPayload {
    /// A payload of `fields`, keeping only those [`allowed_fields`] lists for `bridge`.
    pub fn of(
        bridge: &str,
        account: &str,
        label: &str,
        salt: &str,
        mut fields: BTreeMap<String, SecretValue>,
    ) -> BridgeLoginPayload {
        fields.retain(|name, _| allowed_fields(bridge).contains(&name.as_str()));
        BridgeLoginPayload {
            schema: SCHEMA,
            kind: SecretKind::BridgeLogin,
            bridge: bridge.to_owned(),
            account: account.to_owned(),
            label: label.to_owned(),
            salt: salt.to_owned(),
            fields,
        }
    }

    /// The payload bytes. Hold them no longer than needed: they carry the values.
    pub fn encode(&self) -> Vec<u8> {
        // Strings and an enum only; serialising cannot fail.
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Read `payload`, dropping every field `bridge` may not sync. `None` when malformed, of
    /// another schema or kind, badly named, or left with no field.
    pub fn decode(payload: &[u8]) -> Option<BridgeLoginPayload> {
        let mut p = serde_json::from_slice::<BridgeLoginPayload>(payload).ok()?;
        let allowed = allowed_fields(&p.bridge);
        p.fields.retain(|name, _| allowed.contains(&name.as_str()));
        let ok = p.schema == SCHEMA
            && p.kind == SecretKind::BridgeLogin
            && name_ok(&p.bridge)
            && name_ok(&p.account)
            && label_ok(&p.label)
            && !p.fields.is_empty();
        ok.then_some(p)
    }

    /// The local id this sign-in syncs under.
    pub fn local_id(&self) -> String {
        local_id(&self.bridge, &self.account)
    }

    /// Whether `other` is the same sign-in with the same values (salts differ per device).
    pub fn same(&self, other: &BridgeLoginPayload) -> bool {
        self.local_id() == other.local_id()
            && self.fields.len() == other.fields.len()
            && (self.fields.iter().zip(&other.fields))
                .all(|((n, a), (m, b))| n == m && a.expose() == b.expose())
    }
}

/// Reads the `fields` map, skipping the value of every name no bridge may sync unread.
fn allowed_only<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, SecretValue>, D::Error> {
    struct Fields;
    impl<'de> Visitor<'de> for Fields {
        type Value = BTreeMap<String, SecretValue>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a map of sign-in fields")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = BTreeMap::new();
            while let Some(name) = map.next_key::<String>()? {
                if any_allowed(&name) {
                    out.insert(name, map.next_value::<SecretValue>()?);
                } else {
                    map.next_value::<IgnoredAny>()?;
                }
            }
            Ok(out)
        }
    }
    d.deserialize_map(Fields)
}

/// A sign-in pulled from another device. Names only; the values stay in the credential store.
/// Held in memory for the app run only: after a restart the list starts empty, because a
/// record already pulled is not pulled again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PulledLogin {
    pub bridge: String,
    pub account: String,
    pub label: String,
}

/// Whether `account` of `bridge` is signed in on this device: listed in `cfg` with stored
/// credentials. An account pulled from another device is listed without any (an ADR-0084 shell)
/// and is not signed in.
pub fn signed_in_here(cfg: &Config, bridge: &str, account: &str) -> bool {
    (cfg.bridges.get(bridge)).is_some_and(|b| {
        (b.accounts.iter()).any(|a| a.account_id == account && !a.credential_refs.is_empty())
    })
}

/// The `pulled` sign-ins whose account is not signed in on this device yet, each once: those this
/// device still has to sign in to.
pub fn pending_replays(cfg: &Config, pulled: &[PulledLogin]) -> Vec<PulledLogin> {
    let mut out: Vec<PulledLogin> = Vec::new();
    for p in pulled {
        if !signed_in_here(cfg, &p.bridge, &p.account)
            && !out
                .iter()
                .any(|o| o.bridge == p.bridge && o.account == p.account)
        {
            out.push(p.clone());
        }
    }
    out
}

#[cfg(test)]
#[path = "bridge_login_tests.rs"]
pub(super) mod tests;
