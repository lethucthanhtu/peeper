//! A scripted [`Http`] for tests: no network.

use std::collections::BTreeMap;
use std::sync::Mutex;

use camdeck_core::sync::lock;

use super::{Http, HttpError, skipping};

/// What a URL answers.
#[derive(Clone)]
pub enum Reply {
    Ok(u16, Vec<u8>),
    Err(HttpError),
    /// The body, but the connection drops after `n` bytes; the next request gets all of it.
    CutOnce(Vec<u8>, usize),
}

/// Answers from a table and records every URL asked (with the range offset).
#[derive(Default)]
pub struct FakeHttp {
    replies: Mutex<BTreeMap<String, Reply>>,
    asked: Mutex<Vec<(String, u64)>>,
    /// Whether range requests are honoured (206); otherwise the whole body comes with 200.
    ranges: bool,
}

impl FakeHttp {
    pub fn on(self, url: &str, status: u16, body: &[u8]) -> FakeHttp {
        lock(&self.replies).insert(url.to_owned(), Reply::Ok(status, body.to_vec()));
        self
    }

    pub fn fail(self, url: &str, e: HttpError) -> FakeHttp {
        lock(&self.replies).insert(url.to_owned(), Reply::Err(e));
        self
    }

    /// `url` serves `body`, but the first request breaks off after `after` bytes.
    pub fn cut_once(self, url: &str, body: &[u8], after: usize) -> FakeHttp {
        lock(&self.replies).insert(url.to_owned(), Reply::CutOnce(body.to_vec(), after));
        self
    }

    /// Honour `Range` requests with 206.
    pub fn with_ranges(mut self) -> FakeHttp {
        self.ranges = true;
        self
    }

    pub fn asked(&self) -> Vec<String> {
        lock(&self.asked).iter().map(|(u, _)| u.clone()).collect()
    }

    /// The range offsets asked for `url`, in order.
    pub fn offsets(&self, url: &str) -> Vec<u64> {
        lock(&self.asked)
            .iter()
            .filter(|(u, _)| u == url)
            .map(|(_, o)| *o)
            .collect()
    }

    fn serve(
        &self,
        body: &[u8],
        offset: u64,
        max_bytes: u64,
        limit: Option<usize>,
        sink: &mut dyn FnMut(&[u8]) -> std::io::Result<()>,
    ) -> Result<u16, HttpError> {
        let (status, from) = if offset > 0 && self.ranges {
            if offset >= body.len() as u64 {
                return Ok(416);
            }
            (206, offset as usize)
        } else {
            (200, 0)
        };
        let mut skip_sink;
        let sink: &mut dyn FnMut(&[u8]) -> std::io::Result<()> = if status == 200 && offset > 0 {
            skip_sink = skipping(offset, sink);
            &mut skip_sink
        } else {
            sink
        };
        let rest = &body[from..];
        let delivered = (rest.len() as u64).saturating_sub(if status == 200 { offset } else { 0 });
        if delivered > max_bytes {
            return Err(HttpError::TooLarge);
        }
        let end = limit.map_or(rest.len(), |n| n.saturating_sub(from).min(rest.len()));
        for chunk in rest[..end].chunks(7) {
            sink(chunk).map_err(|e| HttpError::Sink(e.to_string()))?;
        }
        if end < rest.len() {
            return Err(HttpError::Offline);
        }
        Ok(status)
    }
}

impl Http for FakeHttp {
    fn get(
        &self,
        url: &str,
        offset: u64,
        max_bytes: u64,
        sink: &mut dyn FnMut(&[u8]) -> std::io::Result<()>,
    ) -> Result<u16, HttpError> {
        lock(&self.asked).push((url.to_owned(), offset));
        let reply = lock(&self.replies).get(url).cloned();
        match reply {
            None => Err(HttpError::Offline),
            Some(Reply::Err(e)) => Err(e),
            Some(Reply::Ok(status, body)) => {
                if !(200..300).contains(&status) {
                    return Ok(status);
                }
                self.serve(&body, offset, max_bytes, None, sink)
            }
            Some(Reply::CutOnce(body, after)) => {
                lock(&self.replies).insert(url.to_owned(), Reply::Ok(200, body.clone()));
                self.serve(&body, offset, max_bytes, Some(after), sink)
            }
        }
    }
}
