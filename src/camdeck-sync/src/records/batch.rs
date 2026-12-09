//! Sealing the queue and splitting it into calls the server accepts (ADR-0063).

use std::collections::HashMap;

use crate::keyring::Keyring;

use super::envelope::{Binding, seal_record, seal_tombstone};
use super::hlc::Hlc;
use super::merge::LocalItem;
use super::state::SyncState;
use super::{RecordError, Row};

/// Most rows the server takes in one call.
pub const MAX_ROWS_PER_CALL: usize = 100;
/// Most envelope bytes (decoded) the server takes in one call (1 MiB).
pub const MAX_BYTES_PER_CALL: usize = 1024 * 1024;

/// The sealed queue.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outgoing {
    /// Rows to push, in record id order.
    pub rows: Vec<Row>,
    /// Queued versions left out because their envelope is over the size limit. They stay queued.
    pub too_large: usize,
}

/// Seal every queued version. Tombstones seal the tombstone marker, so a deleted row is only
/// believed when it carries a valid envelope. A queued live record whose item is
/// gone is left for the next [`super::merge::detect`] to turn into a tombstone.
pub fn outgoing(
    state: &SyncState,
    items: &[LocalItem],
    keyring: &Keyring,
    user_id: &str,
) -> Result<Outgoing, RecordError> {
    let index: HashMap<_, _> = items
        .iter()
        .map(|i| ((i.kind, i.local_id.as_str()), i))
        .collect();
    let mut out = Outgoing::default();
    for (id, entry) in state.records.iter().filter(|(_, e)| e.dirty) {
        let hlc = Hlc::parse(&entry.hlc)?;
        let binding = Binding {
            kind: entry.kind,
            record_id: id,
            user_id,
            hlc: &hlc,
        };
        let sealed = if entry.deleted {
            seal_tombstone(keyring, binding)
        } else {
            let Some(item) = entry
                .local_id
                .as_deref()
                .and_then(|l| index.get(&(entry.kind, l)))
            else {
                continue;
            };
            seal_record(keyring, binding, &item.payload)
        };
        let envelope = match sealed {
            Ok(env) => env,
            Err(RecordError::TooLarge) => {
                out.too_large += 1;
                continue;
            }
            Err(e) => return Err(e),
        };
        out.rows.push(Row {
            record_id: id.clone(),
            kind: entry.kind.as_str().to_owned(),
            hlc: entry.hlc.clone(),
            deleted: entry.deleted,
            envelope: Some(envelope),
        });
    }
    Ok(out)
}

/// Split rows into calls of at most [`MAX_ROWS_PER_CALL`] rows and [`MAX_BYTES_PER_CALL`]
/// envelope bytes, keeping their order.
pub fn batches(rows: Vec<Row>) -> Vec<Vec<Row>> {
    let mut out: Vec<Vec<Row>> = Vec::new();
    let mut bytes = 0;
    for row in rows {
        let size = row.envelope.as_ref().map_or(0, Vec::len);
        let full = out
            .last()
            .is_none_or(|b| b.len() >= MAX_ROWS_PER_CALL || bytes + size > MAX_BYTES_PER_CALL);
        if full {
            out.push(Vec::new());
            bytes = 0;
        }
        bytes += size;
        if let Some(batch) = out.last_mut() {
            batch.push(row);
        }
    }
    out
}

/// Clear the queue flag of versions the server holds now. A version restamped since it was sealed
/// stays queued. Rows the server kept an equal or newer version of count as held: the next pull
/// brings the newer one.
pub fn mark_pushed(state: &mut SyncState, rows: &[Row]) {
    for row in rows {
        if let Some(entry) = state.records.get_mut(&row.record_id)
            && entry.hlc == row.hlc
        {
            entry.dirty = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RecordKind;
    use crate::records::envelope::{MAX_ENVELOPE_BYTES, TOMBSTONE_MARKER, open_record};
    use crate::records::state::Entry;

    const W: &str = "00000000-0000-4000-8000-000000000001";
    const U: &str = "00000000-0000-4000-8000-0000000000bb";

    fn stamp(ms: u64) -> String {
        format!("{ms:013}-000000-{W}")
    }

    fn entry(local: Option<&str>, deleted: bool, dirty: bool) -> Entry {
        Entry {
            kind: RecordKind::Camera,
            local_id: local.map(str::to_owned),
            hlc: stamp(7),
            deleted,
            digest: None,
            dirty,
        }
    }

    fn item(local: &str, payload: Vec<u8>) -> LocalItem {
        LocalItem {
            kind: RecordKind::Camera,
            local_id: local.to_owned(),
            payload,
        }
    }

    fn row(id: usize, size: usize) -> Row {
        Row {
            record_id: format!("{id:04}"),
            kind: "camera".to_owned(),
            hlc: stamp(1),
            deleted: size == 0,
            envelope: (size > 0).then(|| vec![0; size]),
        }
    }

    #[test]
    fn seals_queued_versions_and_skips_clean_and_oversized_ones() {
        let keyring = Keyring::generate().expect("keyring");
        let mut state = SyncState::new(W.to_owned());
        state
            .records
            .insert("a".into(), entry(Some("cam"), false, true));
        state.records.insert("b".into(), entry(None, true, true));
        state
            .records
            .insert("c".into(), entry(Some("clean"), false, false));
        state
            .records
            .insert("d".into(), entry(Some("big"), false, true));
        state
            .records
            .insert("e".into(), entry(Some("gone"), false, true));
        let items = [
            item("cam", b"x".to_vec()),
            item("clean", b"y".to_vec()),
            item("big", vec![0; MAX_ENVELOPE_BYTES]),
        ];
        let out = outgoing(&state, &items, &keyring, U).expect("outgoing");
        assert_eq!(out.too_large, 1);
        let ids: Vec<_> = out.rows.iter().map(|r| r.record_id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert!(out.rows[1].deleted);
        let hlc = Hlc::parse(&stamp(7)).expect("hlc");
        let binding = |record_id| Binding {
            kind: RecordKind::Camera,
            record_id,
            user_id: U,
            hlc: &hlc,
        };
        let env = out.rows[0].envelope.as_deref().expect("envelope");
        assert_eq!(
            open_record(&keyring, binding("a"), env).expect("open"),
            b"x"
        );
        // A tombstone is sealed too, so the server cannot make one.
        let env = out.rows[1].envelope.as_deref().expect("tombstone envelope");
        assert_eq!(
            open_record(&keyring, binding("b"), env).expect("open"),
            TOMBSTONE_MARKER
        );
    }

    #[test]
    fn batches_respect_row_and_byte_limits() {
        let rows: Vec<_> = (0..250).map(|i| row(i, 0)).collect();
        let sizes: Vec<_> = batches(rows).iter().map(Vec::len).collect();
        assert_eq!(sizes, [100, 100, 50]);

        let quarter = MAX_BYTES_PER_CALL / 4;
        let rows: Vec<_> = (0..9).map(|i| row(i, quarter)).collect();
        let split = batches(rows);
        assert_eq!(split.iter().map(Vec::len).collect::<Vec<_>>(), [4, 4, 1]);
        for b in &split {
            let bytes: usize = b
                .iter()
                .filter_map(|r| r.envelope.as_ref())
                .map(Vec::len)
                .sum();
            assert!(bytes <= MAX_BYTES_PER_CALL);
        }
        assert!(batches(Vec::new()).is_empty());
    }

    #[test]
    fn mark_pushed_keeps_versions_restamped_meanwhile() {
        let mut state = SyncState::new(W.to_owned());
        state
            .records
            .insert("a".into(), entry(Some("x"), false, true));
        state
            .records
            .insert("b".into(), entry(Some("y"), false, true));
        let mut old = row(0, 1);
        old.record_id = "b".into();
        old.hlc = stamp(3);
        let mut same = row(0, 1);
        same.record_id = "a".into();
        same.hlc = stamp(7);
        mark_pushed(&mut state, &[same, old]);
        assert!(!state.records["a"].dirty);
        assert!(state.records["b"].dirty);
    }
}
