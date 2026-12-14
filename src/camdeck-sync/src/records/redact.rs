//! `Debug` for the types that carry a decrypted payload: it shows the payload size, never the
//! bytes, since a payload can hold a camera password.

use std::fmt;

use super::merge::{Change, LocalItem};
use super::open::Pulled;

/// Stands in for a payload in `Debug` output.
struct Bytes(usize);

impl fmt::Debug for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<{} bytes>", self.0)
    }
}

impl fmt::Debug for LocalItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalItem")
            .field("kind", &self.kind)
            .field("local_id", &self.local_id)
            .field("payload", &Bytes(self.payload.len()))
            .finish()
    }
}

impl fmt::Debug for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Upsert {
                kind,
                local_id,
                payload,
            } => f
                .debug_struct("Upsert")
                .field("kind", kind)
                .field("local_id", local_id)
                .field("payload", &Bytes(payload.len()))
                .finish(),
            Self::Delete { kind, local_id } => f
                .debug_struct("Delete")
                .field("kind", kind)
                .field("local_id", local_id)
                .finish(),
        }
    }
}

impl fmt::Debug for Pulled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pulled")
            .field("record_id", &self.record_id)
            .field("kind", &self.kind)
            .field("hlc", &self.hlc)
            .field("payload", &self.payload.as_ref().map(|p| Bytes(p.len())))
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RecordKind;
    use crate::records::hlc::Hlc;

    const FAKE: &[u8] = b"fake-password";

    fn shows_no_payload(text: &str) {
        let bytes = format!("{:?}", FAKE.to_vec());
        assert!(
            !text.contains("fake-password") && !text.contains(&bytes[1..10]),
            "{text}"
        );
        assert!(text.contains("<13 bytes>"), "{text}");
    }

    #[test]
    fn debug_output_shows_the_payload_size_only() {
        let (kind, local_id) = (RecordKind::Secret, "lan:aa".to_owned());
        let payload = FAKE.to_vec();
        shows_no_payload(&format!(
            "{:?}",
            LocalItem {
                kind,
                local_id: local_id.clone(),
                payload: payload.clone()
            }
        ));
        shows_no_payload(&format!(
            "{:?}",
            Change::Upsert {
                kind,
                local_id,
                payload: payload.clone()
            }
        ));
        let stamp = "0000000000001-000000-00000000-0000-4000-8000-000000000001";
        let hlc = Hlc::parse(stamp).expect("hlc");
        let record_id = "r1".to_owned();
        shows_no_payload(&format!(
            "{:?}",
            Pulled {
                record_id,
                kind,
                hlc,
                payload: Some(payload)
            }
        ));
    }
}
