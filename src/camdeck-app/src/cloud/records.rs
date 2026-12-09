//! Moving sealed record rows to and from the sync backend (ADR-0063).
//!
//! [`RecordTransport`] is the seam the record sync runs against; [`SupabaseRecords`] is the real
//! one: PostgREST reads of the account's own `records` rows (row level security limits them to the
//! signed-in user) and the `put_records` RPC for every write. Envelopes travel as PostgREST
//! `bytea` hex text. Nothing here sees plaintext: rows arrive sealed and leave sealed.

use std::sync::Arc;

use camdeck_sync::records::Row;
use serde::Deserialize;
use serde_json::{Value, json};
use thiserror::Error;

use super::auth::AuthError;
use super::http::ApiRequest;
use super::session::Sessions;
use super::wire::{bytea, from_bytea};

/// Rows per listing page. PostgREST caps a response at its configured row limit; this stays
/// under the usual 1000.
pub const LIST_PAGE: usize = 500;
/// Live rows per fetch. An envelope is at most 256 KiB, twice that as hex text, so this many fit
/// the client's 8 MiB answer limit with room to spare.
pub const FETCH_CHUNK: usize = 12;
/// Rows one listing may return in all. The server holds at most 10 000 rows per account, so more
/// than this is a server (or a man in the middle) feeding the client without end.
pub const MAX_LIST_ROWS: usize = 10_000;
/// Envelope bytes one fetch may return in all: the account's whole storage quota.
pub const MAX_PULL_BYTES: usize = 32 * 1024 * 1024;

/// Why a transport call failed. Each maps to one thing the user can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum TransportError {
    /// No connection, or no usable answer.
    #[error("the sync service could not be reached")]
    Offline,
    /// The session ended: sign in again.
    #[error("the sync session ended")]
    SignIn,
    /// The account's storage or record quota is full (413).
    #[error("the account's sync storage is full")]
    Full,
    /// Too many calls or bytes this hour (429).
    #[error("the sync service asked to slow down")]
    Limited,
    /// The server refused the call as malformed (400), e.g. a clock stamp too far ahead.
    #[error("the sync service refused the records")]
    Rejected,
    /// Any other server answer.
    #[error("the sync service failed")]
    Server,
}

/// The account's record rows on the backend.
pub trait RecordTransport: Send + Sync {
    /// The signed-in account's id, which every envelope is bound to.
    fn user_id(&self) -> Option<String>;
    /// Every row (no envelopes), or only rows stamped after `since` (text order), sorted by
    /// record id.
    fn list(&self, since: Option<&str>) -> Result<Vec<Row>, TransportError>;
    /// The rows `ids` with their envelopes. Unknown ids are left out.
    fn fetch(&self, ids: &[String]) -> Result<Vec<Row>, TransportError>;
    /// Writes one batch (at most 100 rows and 1 MiB of envelopes); returns how many rows the
    /// server stored. A row whose stamp is not newer than the stored one is skipped there.
    fn put(&self, rows: &[Row]) -> Result<usize, TransportError>;
}

fn status_error(status: u16) -> TransportError {
    match status {
        400 => TransportError::Rejected,
        401 | 403 => TransportError::SignIn,
        413 => TransportError::Full,
        429 => TransportError::Limited,
        _ => TransportError::Server,
    }
}

fn auth_error(e: AuthError) -> TransportError {
    match e {
        AuthError::Refused => TransportError::SignIn,
        AuthError::Network => TransportError::Offline,
    }
}

/// Record ids are UUIDs on the server; anything else is refused before it goes into a filter.
fn is_uuid(id: &str) -> bool {
    uuid::Uuid::try_parse(id).is_ok()
}

/// A clock stamp is digits, dashes and lower case hex; anything else is refused before it goes
/// into a filter.
fn is_stamp(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || b == b'-' || (b'a'..=b'f').contains(&b))
}

#[derive(Deserialize)]
struct WireRow {
    record_id: String,
    kind: String,
    hlc: String,
    deleted: bool,
    #[serde(default)]
    envelope: Option<String>,
}

impl WireRow {
    fn into_row(self) -> Result<Row, TransportError> {
        let envelope = match self.envelope {
            Some(text) => Some(from_bytea(&text).ok_or(TransportError::Server)?),
            None => None,
        };
        Ok(Row {
            record_id: self.record_id,
            kind: self.kind,
            hlc: self.hlc,
            deleted: self.deleted,
            envelope,
        })
    }
}

fn wire_row(row: &Row) -> Value {
    json!({
        "record_id": row.record_id,
        "kind": row.kind,
        "hlc": row.hlc,
        "deleted": row.deleted,
        "envelope": row.envelope.as_deref().map(bytea),
    })
}

/// [`RecordTransport`] on Supabase.
pub struct SupabaseRecords {
    sessions: Arc<Sessions>,
}

impl SupabaseRecords {
    pub fn new(sessions: Arc<Sessions>) -> SupabaseRecords {
        SupabaseRecords { sessions }
    }

    fn call(&self, req: &ApiRequest) -> Result<String, TransportError> {
        let res = self.sessions.authed(req).map_err(auth_error)?;
        if res.ok() {
            Ok(res.body)
        } else {
            Err(status_error(res.status))
        }
    }

    fn rows(&self, path: &str) -> Result<Vec<Row>, TransportError> {
        let body = self.call(&ApiRequest::rest_get(path))?;
        let rows: Vec<WireRow> = serde_json::from_str(&body).map_err(|_| TransportError::Server)?;
        rows.into_iter().map(WireRow::into_row).collect()
    }
}

impl RecordTransport for SupabaseRecords {
    fn user_id(&self) -> Option<String> {
        self.sessions.user_id()
    }

    fn list(&self, since: Option<&str>) -> Result<Vec<Row>, TransportError> {
        let filter = match since {
            Some(s) if is_stamp(s) => format!("&hlc=gt.{s}"),
            Some(_) => return Err(TransportError::Rejected),
            None => String::new(),
        };
        let mut out = Vec::new();
        loop {
            let page = self.rows(&format!(
                "records?select=record_id,kind,hlc,deleted{filter}&order=record_id.asc\
                 &limit={LIST_PAGE}&offset={}",
                out.len()
            ))?;
            let n = page.len();
            out.extend(page);
            if out.len() > MAX_LIST_ROWS {
                return Err(TransportError::Rejected);
            }
            if n < LIST_PAGE {
                return Ok(out);
            }
        }
    }

    fn fetch(&self, ids: &[String]) -> Result<Vec<Row>, TransportError> {
        if !ids.iter().all(|id| is_uuid(id)) {
            return Err(TransportError::Rejected);
        }
        let mut out = Vec::new();
        let mut bytes = 0_usize;
        for chunk in ids.chunks(FETCH_CHUNK) {
            let rows = self.rows(&format!(
                "records?select=record_id,kind,hlc,deleted,envelope&record_id=in.({})",
                chunk.join(",")
            ))?;
            // A row nobody asked for is dropped, not trusted and not counted.
            for row in rows.into_iter().filter(|r| chunk.contains(&r.record_id)) {
                bytes += row.envelope.as_ref().map_or(0, Vec::len);
                if bytes > MAX_PULL_BYTES {
                    return Err(TransportError::Rejected);
                }
                out.push(row);
            }
        }
        Ok(out)
    }

    fn put(&self, rows: &[Row]) -> Result<usize, TransportError> {
        let records: Vec<Value> = rows.iter().map(wire_row).collect();
        let body = self.call(&ApiRequest::rpc(
            "put_records",
            json!({ "records": records }).to_string(),
        ))?;
        serde_json::from_str(&body).map_err(|_| TransportError::Server)
    }
}

#[cfg(test)]
#[path = "records_tests.rs"]
mod tests;
