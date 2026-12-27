//! What the tracking story window shows: the live stories, the cameras and the learned links
//! between them, with names resolved. Built per frame from the hub while the window is open.

use std::collections::{HashMap, HashSet};

use camdeck_sitemap::{CameraKey, Node, PairState, Story, StoryState, ZoneId};

use super::Hub;

/// How far a camera pair's transit times are learned.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Learned {
    /// `k` walk-throughs seen of the `n` needed before a prediction.
    Learning { k: u32, n: u32 },
    /// Enough walk-throughs: the pair predicts arrival windows.
    Linked,
}

/// A learned link between two cameras (unordered; `a` sorts before `b`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Link {
    pub a: CameraKey,
    pub b: CameraKey,
    pub learned: Learned,
}

/// Why a camera's stories are paused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hold {
    /// Moved off its preset: its view is unknown until it is re-located.
    Moved,
    /// Analysed under 2 fps: too slow to follow people.
    Slow,
}

/// A camera on the schematic graph.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Camera {
    pub key: CameraKey,
    pub name: String,
    pub hold: Option<Hold>,
}

/// Everything the story window draws. RAM only, like the stories it holds.
pub struct Site {
    /// Live stories, oldest first; ended ones are left out.
    pub stories: Vec<Story>,
    /// Cameras by name.
    pub cameras: Vec<Camera>,
    pub links: Vec<Link>,
    /// The camera each zone belongs to.
    pub zones: HashMap<ZoneId, CameraKey>,
}

impl Site {
    /// The name of camera `key`, or its key when the camera is gone.
    pub fn name(&self, key: &CameraKey) -> String {
        self.cameras
            .iter()
            .find(|c| c.key == *key)
            .map_or_else(|| key.0.clone(), |c| c.name.clone())
    }

    /// Why camera `key` is paused, if it is.
    pub fn hold(&self, key: &CameraKey) -> Option<Hold> {
        self.cameras
            .iter()
            .find(|c| c.key == *key)
            .and_then(|c| c.hold)
    }

    /// Whether cameras `a` and `b` have a learned link (either direction).
    pub fn linked(&self, a: &CameraKey, b: &CameraKey) -> bool {
        self.links.iter().any(|l| {
            l.learned == Learned::Linked && ((l.a == *a && l.b == *b) || (l.a == *b && l.b == *a))
        })
    }

    /// Whether camera `key` has any link, learned or still learning.
    pub fn has_link(&self, key: &CameraKey) -> bool {
        self.links.iter().any(|l| l.a == *key || l.b == *key)
    }
}

impl Hub {
    /// The site as of the last feed or tick, with camera names from `name`.
    pub fn site(&self, name: impl Fn(&CameraKey) -> String) -> Site {
        let engine = self.engine();
        let stories: Vec<Story> = self
            .stories()
            .iter()
            .filter(|s| s.state != StoryState::Ended)
            .cloned()
            .collect();
        let stats = engine.transit().stats();
        let mut zones = HashMap::new();
        let wanted = stats.iter().flat_map(|s| [s.a, s.b]).chain(
            stories
                .iter()
                .flat_map(|s| &s.top)
                .filter_map(|ranked| match ranked.node {
                    Node::Zone(z) => Some(z),
                    _ => None,
                }),
        );
        for z in wanted {
            if let Some(view) = engine.zones().view_of(z) {
                zones.insert(z, view.camera.clone());
            }
        }
        let mut links: Vec<Link> = Vec::new();
        for s in &stats {
            let (Some(ca), Some(cb)) = (zones.get(&s.a), zones.get(&s.b)) else {
                continue;
            };
            if ca == cb {
                continue;
            }
            let learned = match engine.transit().state(s.a, s.b) {
                PairState::Ready { .. } => Learned::Linked,
                PairState::Learning { k, n } => Learned::Learning { k, n },
            };
            add_link(&mut links, ca, cb, learned);
        }
        let mut keys: HashSet<&CameraKey> = self.camera_keys().collect();
        keys.extend(
            stories
                .iter()
                .flat_map(|s| [Some(&s.from), s.toward.as_ref()])
                .flatten(),
        );
        let mut cameras: Vec<Camera> = keys
            .into_iter()
            .map(|key| Camera {
                key: key.clone(),
                name: name(key),
                hold: if self.moved(key) {
                    Some(Hold::Moved)
                } else if self.degraded(key) {
                    Some(Hold::Slow)
                } else {
                    None
                },
            })
            .collect();
        cameras.sort_by(|x, y| x.name.cmp(&y.name).then_with(|| x.key.0.cmp(&y.key.0)));
        Site {
            stories,
            cameras,
            links,
            zones,
        }
    }
}

/// Merge one zone pair into the camera links: a camera pair is as far along as its best zone pair.
fn add_link(links: &mut Vec<Link>, ca: &CameraKey, cb: &CameraKey, learned: Learned) {
    let (a, b) = if ca.0 <= cb.0 { (ca, cb) } else { (cb, ca) };
    let rank = |l: Learned| match l {
        Learned::Linked => u32::MAX,
        Learned::Learning { k, .. } => k,
    };
    match links.iter_mut().find(|l| l.a == *a && l.b == *b) {
        Some(l) if rank(learned) > rank(l.learned) => l.learned = learned,
        Some(_) => {}
        None => links.push(Link {
            a: a.clone(),
            b: b.clone(),
            learned,
        }),
    }
}

/// The name to show for camera `key`: the display name of a camera with that key (a LAN camera
/// and its cloud twin share one), or the key itself when no camera has it any more.
pub fn camera_name(state: &crate::state::AppState, key: &CameraKey) -> String {
    state
        .cameras
        .iter()
        .find(|c| super::hub::key_of(state, &c.id) == *key)
        .map_or_else(|| key.0.clone(), |c| state.display_name(&c.id))
}
