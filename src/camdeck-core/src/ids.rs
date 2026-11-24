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

impl DeviceId {
    pub fn lan(uuid: &str) -> Self {
        Self(format!("lan:{uuid}").into())
    }

    pub fn bridge(bridge: &str, vendor: &str) -> Self {
        Self(format!("bridge:{bridge}:{vendor}").into())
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
    fn ids_serialize_as_plain_strings() {
        let id = DeviceId::bridge("fake", "cam-1");
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, r#""bridge:fake:cam-1""#);
        assert_eq!(serde_json::from_str::<DeviceId>(&json).unwrap(), id);
        assert_eq!(&*CredentialRef::lan("u1").0, "lan/u1");
    }
}
