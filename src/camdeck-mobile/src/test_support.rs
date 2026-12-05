//! Shared test doubles and polling helpers for `camdeck-mobile` unit tests.

use std::sync::Mutex;
use std::time::Duration;

pub(crate) use camdeck_core::test_support::{poll_until, wait_until};

use crate::types::{AccessUnit, StreamEnd, VideoFormat, VideoSink};

/// Video sink that records every `on_end` reason.
#[derive(Default)]
pub(crate) struct EndSink {
    ends: Mutex<Vec<StreamEnd>>,
}

impl VideoSink for EndSink {
    fn on_format(&self, _format: VideoFormat) {}
    fn on_access_unit(&self, _au: AccessUnit) {}
    fn on_end(&self, reason: StreamEnd) {
        self.ends.lock().unwrap().push(reason);
    }
}

impl EndSink {
    pub(crate) fn ends(&self) -> Vec<StreamEnd> {
        self.ends.lock().unwrap().clone()
    }

    pub(crate) fn wait_end(&self) -> Vec<StreamEnd> {
        poll_until(Duration::from_secs(10), Duration::from_millis(10), || {
            !self.ends.lock().unwrap().is_empty()
        });
        self.ends()
    }
}
