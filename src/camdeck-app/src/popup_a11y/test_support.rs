//! A recording [`A11yPlatform`] for tests of the popup screen-reader layer and of the code that
//! drives it.

use std::sync::Arc;

use eframe::egui::mutex::Mutex;

use super::{A11yLink, A11yPlatform};
use eframe::egui::accesskit::TreeUpdate;

/// What the fake platform saw.
#[derive(Debug, PartialEq)]
pub(crate) enum Call {
    Attach(isize),
    Update(isize, Vec<Option<String>>),
    Detach(isize),
}

/// Records every call; keeps the links so a test can play the screen reader.
#[derive(Clone, Default)]
pub(crate) struct Fake {
    pub(crate) calls: Arc<Mutex<Vec<Call>>>,
    pub(crate) links: Arc<Mutex<Vec<Arc<A11yLink>>>>,
    pub(crate) refuse: bool,
}

impl Fake {
    pub(crate) fn calls(&self) -> Vec<Call> {
        std::mem::take(&mut *self.calls.lock())
    }
    pub(crate) fn link(&self) -> Arc<A11yLink> {
        Arc::clone(&self.links.lock()[0])
    }
}

impl A11yPlatform for Fake {
    fn attach(&self, hwnd: isize, link: Arc<A11yLink>) -> bool {
        if self.refuse {
            return false;
        }
        self.calls.lock().push(Call::Attach(hwnd));
        self.links.lock().push(link);
        true
    }
    fn update(&self, hwnd: isize, tree: TreeUpdate) {
        let labels = tree
            .nodes
            .iter()
            .map(|(_, node)| node.label().map(str::to_owned))
            .collect();
        self.calls.lock().push(Call::Update(hwnd, labels));
    }
    fn detach(&self, hwnd: isize) {
        self.calls.lock().push(Call::Detach(hwnd));
    }
}
