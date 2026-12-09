//! Turning pulled rows into versions the merge can use.

use crate::RecordKind;
use crate::keyring::Keyring;

use super::Row;
use super::envelope::{Binding, TOMBSTONE_MARKER, open_record};
use super::hlc::Hlc;
use super::state::SyncState;

/// One pulled version that opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pulled {
    /// Record id.
    pub record_id: String,
    /// Record kind.
    pub kind: RecordKind,
    /// Clock stamp of the version.
    pub hlc: Hlc,
    /// Decrypted payload, or `None` for a tombstone.
    pub payload: Option<Vec<u8>>,
}

/// Pulled rows after opening.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Opened {
    /// Versions that opened, sorted by record id.
    pub rows: Vec<Pulled>,
    /// Ids of rows of a synced kind that could not be opened (malformed stamp, missing
    /// envelope, unknown key or version, tampered ciphertext, a deleted row that is not a sealed
    /// tombstone).
    pub unreadable: Vec<String>,
    /// Highest well-formed clock stamp among all rows, readable or not.
    pub max_hlc: Option<Hlc>,
}

/// Open pulled rows of the `kinds` this device syncs. Rows of other kinds are skipped, so a newer
/// app can add kinds without older ones calling them unreadable.
pub fn open_rows(keyring: &Keyring, user_id: &str, rows: &[Row], kinds: &[RecordKind]) -> Opened {
    let mut out = Opened::default();
    for row in rows {
        let Some(kind) = RecordKind::parse(&row.kind).filter(|k| kinds.contains(k)) else {
            continue;
        };
        let Ok(hlc) = Hlc::parse(&row.hlc) else {
            out.unreadable.push(row.record_id.clone());
            continue;
        };
        if out.max_hlc.as_ref().is_none_or(|m| &hlc > m) {
            out.max_hlc = Some(hlc.clone());
        }
        let binding = Binding {
            kind,
            record_id: &row.record_id,
            user_id,
            hlc: &hlc,
        };
        let opened = row
            .envelope
            .as_deref()
            .and_then(|env| open_record(keyring, binding, env).ok());
        // A tombstone counts only when it opens to the marker under its own binding, so the server
        // cannot delete a record by flipping the flag. A live row never holds the marker.
        let payload = match opened {
            Some(plain) if row.deleted && plain == TOMBSTONE_MARKER => None,
            Some(plain) if !row.deleted && plain != TOMBSTONE_MARKER => Some(plain),
            _ => {
                out.unreadable.push(row.record_id.clone());
                continue;
            }
        };
        out.rows.push(Pulled {
            record_id: row.record_id.clone(),
            kind,
            hlc,
            payload,
        });
    }
    out.rows.sort_by(|a, b| a.record_id.cmp(&b.record_id));
    out
}

/// For a full reconcile: ids from a listing (`record_id`, `kind`, `hlc`) worth fetching. That is
/// rows of a synced kind that are unknown here, newer than the version kept, or were unreadable.
pub fn wanted(state: &SyncState, listing: &[Row], kinds: &[RecordKind]) -> Vec<String> {
    listing
        .iter()
        .filter(|row| RecordKind::parse(&row.kind).is_some_and(|k| kinds.contains(&k)))
        .filter(|row| {
            state.unreadable.contains(&row.record_id)
                || state
                    .records
                    .get(&row.record_id)
                    .is_none_or(|e| row.hlc.as_str() > e.hlc.as_str())
        })
        .map(|row| row.record_id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::envelope::{seal_record, seal_tombstone};
    use crate::records::state::Entry;

    const W: &str = "00000000-0000-4000-8000-000000000001";
    const U: &str = "00000000-0000-4000-8000-0000000000bb";
    const KINDS: &[RecordKind] = &[RecordKind::Camera, RecordKind::Prefs];

    fn stamp(ms: u64) -> String {
        format!("{ms:013}-000000-{W}")
    }

    fn sealed(keyring: &Keyring, id: &str, ms: u64, payload: &[u8]) -> Row {
        let hlc = Hlc::parse(&stamp(ms)).expect("hlc");
        let binding = Binding {
            kind: RecordKind::Camera,
            record_id: id,
            user_id: U,
            hlc: &hlc,
        };
        Row {
            record_id: id.to_owned(),
            kind: "camera".to_owned(),
            hlc: stamp(ms),
            deleted: false,
            envelope: Some(seal_record(keyring, binding, payload).expect("seal")),
        }
    }

    fn tomb(keyring: &Keyring, id: &str, ms: u64) -> Row {
        let hlc = Hlc::parse(&stamp(ms)).expect("hlc");
        let binding = Binding {
            kind: RecordKind::Camera,
            record_id: id,
            user_id: U,
            hlc: &hlc,
        };
        Row {
            record_id: id.to_owned(),
            kind: "camera".to_owned(),
            hlc: stamp(ms),
            deleted: true,
            envelope: Some(seal_tombstone(keyring, binding).expect("seal")),
        }
    }

    #[test]
    fn a_deleted_row_without_a_sealed_tombstone_is_unreadable() {
        let keyring = Keyring::generate().expect("keyring");
        let mut bare = tomb(&keyring, "a", 9);
        bare.envelope = None;
        let mut live_payload = tomb(&keyring, "b", 9);
        live_payload.envelope = sealed(&keyring, "b", 9, b"{\"schema\":1}").envelope;
        let mut junk = tomb(&keyring, "c", 9);
        junk.envelope = Some(vec![0; 40]);
        let opened = open_rows(&keyring, U, &[bare, live_payload, junk], KINDS);
        assert!(opened.rows.is_empty());
        assert_eq!(opened.unreadable, ["a", "b", "c"]);
    }

    #[test]
    fn a_tombstone_replayed_under_another_record_or_stamp_is_unreadable() {
        let keyring = Keyring::generate().expect("keyring");
        let mut other_record = tomb(&keyring, "a", 9);
        other_record.record_id = "b".to_owned();
        let mut restamped = tomb(&keyring, "c", 9);
        restamped.hlc = stamp(10);
        let opened = open_rows(&keyring, U, &[other_record, restamped], KINDS);
        assert!(opened.rows.is_empty());
        assert_eq!(opened.unreadable, ["b", "c"]);
    }

    #[test]
    fn a_live_row_that_seals_the_tombstone_marker_is_unreadable() {
        let keyring = Keyring::generate().expect("keyring");
        let mut row = tomb(&keyring, "a", 9);
        row.deleted = false;
        let opened = open_rows(&keyring, U, &[row], KINDS);
        assert!(opened.rows.is_empty());
        assert_eq!(opened.unreadable, ["a"]);
    }

    #[test]
    fn opens_live_rows_and_tombstones_and_sorts_them() {
        let keyring = Keyring::generate().expect("keyring");
        let tomb = tomb(&keyring, "a", 9);
        let opened = open_rows(&keyring, U, &[sealed(&keyring, "b", 3, b"x"), tomb], KINDS);
        assert_eq!(opened.rows.len(), 2);
        assert_eq!(opened.rows[0].record_id, "a");
        assert_eq!(opened.rows[0].payload, None);
        assert_eq!(opened.rows[1].payload.as_deref(), Some(&b"x"[..]));
        assert_eq!(opened.max_hlc.map(|h| h.ms()), Some(9));
    }

    #[test]
    fn unreadable_rows_are_listed_not_fatal() {
        let keyring = Keyring::generate().expect("keyring");
        let other = Keyring::generate().expect("other");
        let mut bad_hlc = sealed(&keyring, "c", 3, b"x");
        bad_hlc.hlc = "nope".to_owned();
        let mut no_env = sealed(&keyring, "d", 3, b"x");
        no_env.envelope = None;
        let rows = [sealed(&other, "a", 3, b"x"), bad_hlc, no_env];
        let opened = open_rows(&keyring, U, &rows, KINDS);
        assert!(opened.rows.is_empty());
        assert_eq!(opened.unreadable, ["a", "c", "d"]);
    }

    #[test]
    fn rows_of_other_kinds_are_skipped() {
        let keyring = Keyring::generate().expect("keyring");
        let mut layout = sealed(&keyring, "a", 3, b"x");
        layout.kind = "layout".to_owned();
        let mut future = sealed(&keyring, "b", 3, b"x");
        future.kind = "something_new".to_owned();
        let opened = open_rows(&keyring, U, &[layout, future], KINDS);
        assert_eq!(opened, Opened::default());
    }

    #[test]
    fn wanted_lists_unknown_newer_and_unreadable_rows() {
        let mut state = SyncState::new(W.to_owned());
        for id in ["same", "older", "stuck"] {
            state.records.insert(
                id.to_owned(),
                Entry {
                    kind: RecordKind::Camera,
                    local_id: None,
                    hlc: stamp(5),
                    deleted: true,
                    digest: None,
                    dirty: false,
                },
            );
        }
        state.unreadable.insert("stuck".to_owned());
        let row = |id: &str, ms| Row {
            record_id: id.to_owned(),
            kind: "camera".to_owned(),
            hlc: stamp(ms),
            deleted: false,
            envelope: None,
        };
        let listing = [
            row("same", 5),
            row("older", 6),
            row("stuck", 5),
            row("new", 1),
        ];
        assert_eq!(wanted(&state, &listing, KINDS), ["older", "stuck", "new"]);
    }
}
