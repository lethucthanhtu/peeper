//! Keys that identify a camera, one of its views, and the class of a detected object.

use serde::{Deserialize, Serialize};

/// Opaque canonical camera key (ADR-0060 `AppState::area_canonical`). The crate never parses it.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct CameraKey(pub String);

/// One of the fixed views of a camera. A PTZ camera that moves has a different view.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub enum View {
    /// The home position.
    Home,
    /// A numbered PTZ preset.
    Preset(u8),
}

/// A camera together with the view it currently shows. Zones are learned per `ViewKey`.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct ViewKey {
    /// The canonical camera.
    pub camera: CameraKey,
    /// Which view of that camera.
    pub view: View,
}

/// Object class the tracker and the story engine distinguish.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub enum Class {
    /// A person.
    Person,
    /// A car, truck, motorbike or bicycle.
    Vehicle,
    /// An animal.
    Animal,
}
