//! A scripted [`Http`] for tests: no network.

use std::collections::BTreeMap;
use std::sync::Mutex;

use camdeck_core::sync::lock;

use super::{Http, HttpError};

/// What a URL answers.
#[derive(Clone)]
pub enum Reply {
    Ok(u16, Vec<u8>),
    Err(HttpError),
}

/// Answers from a table and records every URL asked.
#[derive(Default)]
pub struct FakeHttp {
    replies: Mutex<BTreeMap<String, Reply>>,
    asked: Mutex<Vec<String>>,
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

    pub fn asked(&self) -> Vec<String> {
        lock(&self.asked).clone()
    }
}

impl Http for FakeHttp {
    fn get(
        &self,
        url: &str,
        max_bytes: u64,
        sink: &mut dyn FnMut(&[u8]) -> std::io::Result<()>,
    ) -> Result<u16, HttpError> {
        lock(&self.asked).push(url.to_owned());
        let reply = lock(&self.replies).get(url).cloned();
        match reply {
            None => Err(HttpError::Offline),
            Some(Reply::Err(e)) => Err(e),
            Some(Reply::Ok(status, body)) => {
                if !(200..300).contains(&status) {
                    return Ok(status);
                }
                if body.len() as u64 > max_bytes {
                    return Err(HttpError::TooLarge);
                }
                for chunk in body.chunks(7) {
                    sink(chunk).map_err(|e| HttpError::Sink(e.to_string()))?;
                }
                Ok(status)
            }
        }
    }
}
