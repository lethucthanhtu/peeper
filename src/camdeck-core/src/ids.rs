//! Owner: T2. Typed identifiers (DeviceId, StreamId, AccountId) with string serde.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

// Hand-written serde: `Arc<str>` needs serde's `rc` feature, which the workspace does not enable.
macro_rules! string_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub Arc<str>);

        impl $name {
            pub fn new(s: impl Into<Arc<str>>) -> Self {
                Self(s.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<&str> for $name {
            fn from(s: &str) -> Self {
                Self(s.into())
            }
        }

        impl From<String> for $name {
            fn from(s: String) -> Self {
                Self(s.into())
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(&self.0)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                String::deserialize(d).map(Self::from)
            }
        }
    };
}

string_id!(
    /// "lan" or "bridge:<bridgeId>".
    ProviderId
);
string_id!(
    /// Stable device id: "lan:<uuid>" or "bridge:<bridgeId>:<vendorId>".
    DeviceId
);
string_id!(
    /// Key into the secret store; never contains the secret itself.
    /// Forms: "lan/<uuid>" and "bridge/<bridgeId>/<accountId>/<name>".
    CredentialRef
);
string_id!(
    /// One open stream session, minted by the provider.
    SessionId
);
string_id!(
    /// A PTZ preset on a device.
    PresetId
);
string_id!(
    /// Key of a LAN preset in the preset table.
    PresetKey
);
string_id!(
    /// An alarm as a bridge or LAN provider names it; unique per device, stable across
    /// polls so the poller can dedup (ADR-0016).
    AlarmId
);

string_id!(
    /// A bridge id as its `bridge.toml` names it (`^[a-z][a-z0-9-]{1,31}$`), e.g. `ezviz`.
    BridgeId
);

/// What a [`ProviderId`] or [`DeviceId`] names: the LAN provider or one bridge (ADR-0017).
///
/// This is the parsed form of the id strings; code matches on it instead of comparing
/// `"lan"` or `"bridge:"` prefixes. The on-disk strings do not change.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProviderKind {
    Lan,
    Bridge(BridgeId),
}

const LAN: &str = "lan";
const BRIDGE_PREFIX: &str = "bridge:";

impl ProviderKind {
    /// The bridge id, or `None` for LAN.
    pub fn bridge_id(&self) -> Option<&BridgeId> {
        match self {
            Self::Lan => None,
            Self::Bridge(id) => Some(id),
        }
    }

    pub fn is_lan(&self) -> bool {
        matches!(self, Self::Lan)
    }

    /// The provider id string for this kind (`"lan"` or `"bridge:<id>"`).
    pub fn provider_id(&self) -> ProviderId {
        match self {
            Self::Lan => ProviderId::new(LAN),
            Self::Bridge(id) => ProviderId::new(format!("{BRIDGE_PREFIX}{id}")),
        }
    }
}

impl fmt::Display for ProviderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lan => f.write_str(LAN),
            Self::Bridge(id) => write!(f, "{BRIDGE_PREFIX}{id}"),
        }
    }
}

impl From<ProviderKind> for ProviderId {
    fn from(kind: ProviderKind) -> Self {
        kind.provider_id()
    }
}

impl ProviderId {
    /// The LAN provider, `"lan"`.
    pub fn lan() -> Self {
        Self::new(LAN)
    }

    /// A bridge provider, `"bridge:<id>"`.
    pub fn bridge(id: &str) -> Self {
        Self::new(format!("{BRIDGE_PREFIX}{id}"))
    }

    /// Parses the id; `None` for a string that is neither `lan` nor `bridge:<id>`.
    pub fn kind(&self) -> Option<ProviderKind> {
        if self.as_str() == LAN {
            return Some(ProviderKind::Lan);
        }
        match self.as_str().strip_prefix(BRIDGE_PREFIX) {
            Some(id) if !id.is_empty() && !id.contains(':') => {
                Some(ProviderKind::Bridge(BridgeId::from(id)))
            }
            _ => None,
        }
    }

    pub fn is_lan(&self) -> bool {
        self.as_str() == LAN
    }

    /// The bridge id of a `bridge:<id>` provider.
    pub fn bridge_id(&self) -> Option<BridgeId> {
        self.kind().and_then(|k| k.bridge_id().cloned())
    }
}

impl DeviceId {
    pub fn lan(uuid: &str) -> Self {
        Self(format!("lan:{uuid}").into())
    }

    pub fn bridge(bridge: &str, vendor: &str) -> Self {
        Self(format!("{BRIDGE_PREFIX}{bridge}:{vendor}").into())
    }

    /// Which provider owns this id: `lan:<uuid>` → LAN, `bridge:<id>:<vendor>` → that
    /// bridge. `None` for any other form.
    pub fn kind(&self) -> Option<ProviderKind> {
        if self.as_str().starts_with("lan:") {
            return Some(ProviderKind::Lan);
        }
        let (bridge, _) = self.bridge_parts()?;
        Some(ProviderKind::Bridge(BridgeId::from(bridge)))
    }

    /// `(bridge id, vendor id)` of a `bridge:<id>:<vendor>` device.
    pub fn bridge_parts(&self) -> Option<(&str, &str)> {
        let rest = self.as_str().strip_prefix(BRIDGE_PREFIX)?;
        match rest.split_once(':') {
            Some((b, v)) if !b.is_empty() => Some((b, v)),
            _ => None,
        }
    }

    /// True for any `bridge:` id (a cloud device).
    pub fn is_bridge(&self) -> bool {
        self.as_str().starts_with(BRIDGE_PREFIX)
    }
}

impl CredentialRef {
    pub fn lan(uuid: &str) -> Self {
        Self(format!("lan/{uuid}").into())
    }

    pub fn bridge(bridge: &str, account: &str, name: &str) -> Self {
        Self(format!("bridge/{bridge}/{account}/{name}").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_ids_have_prefixes() {
        assert_eq!(&*DeviceId::lan("6f1c").0, "lan:6f1c");
        assert_eq!(
            &*CredentialRef::bridge("fake", "acc-1", "token").0,
            "bridge/fake/acc-1/token"
        );
    }

    #[test]
    fn provider_kind_round_trips_the_on_disk_strings() {
        assert_eq!(ProviderId::lan().as_str(), "lan");
        assert_eq!(ProviderId::bridge("ezviz").as_str(), "bridge:ezviz");
        assert_eq!(ProviderId::lan().kind(), Some(ProviderKind::Lan));
        let b = ProviderKind::Bridge(BridgeId::from("imou"));
        assert_eq!(ProviderId::from(b.clone()).as_str(), "bridge:imou");
        assert_eq!(ProviderId::bridge("imou").kind(), Some(b.clone()));
        assert_eq!(b.to_string(), "bridge:imou");
        for bad in ["", "LAN", "bridge:", "bridge:a:b", "cloud"] {
            assert_eq!(ProviderId::new(bad).kind(), None, "{bad:?}");
        }
        let json = serde_json::to_string(&ProviderId::bridge("ezviz")).unwrap();
        assert_eq!(json, r#""bridge:ezviz""#);
    }

    #[test]
    fn device_kind_parses_lan_and_bridge_ids() {
        assert_eq!(DeviceId::lan("u").kind(), Some(ProviderKind::Lan));
        let d = DeviceId::bridge("ezviz", "C1:X");
        assert_eq!(d.bridge_parts(), Some(("ezviz", "C1:X")));
        assert_eq!(
            d.kind().and_then(|k| k.bridge_id().cloned()),
            Some(BridgeId::from("ezviz"))
        );
        assert!(d.is_bridge());
        assert_eq!(DeviceId::new("bridge:x").bridge_parts(), None);
        assert_eq!(DeviceId::new("other").kind(), None);
    }

    #[test]
    fn ids_serialize_as_plain_strings() {
        let id = DeviceId::bridge("fake", "cam-1");
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, r#""bridge:fake:cam-1""#);
        assert_eq!(serde_json::from_str::<DeviceId>(&json).unwrap(), id);
        assert_eq!(&*CredentialRef::lan("u1").0, "lan/u1");
    }
}
