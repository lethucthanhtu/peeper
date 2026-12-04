//! Camdeck mobile engine: the UniFFI crate the Android (Kotlin) and iOS (Swift) shells call.
//!
//! Proc-macro UniFFI (no UDL). The contract is
//! `docs/superpowers/specs/2026-12-04-mobile-engine-contract.md`. The `bindgen` feature adds the
//! `uniffi-bindgen` binary the shells use to generate bindings (never committed).

pub mod engine;
pub mod error;
pub mod notifications;
pub mod tile;
pub mod types;
pub mod vault;

pub use engine::Engine;
pub use error::EngineError;
pub use tile::TileState;
pub use types::{
    AccessUnit, CameraInfo, CameraSource, CloudAccountInfo, CloudBrand, CloudSignInInput,
    CloudSignInResult, DiscoveredCamera, EngineListener, LanCameraInput, LiveQuality, LiveStream,
    NotificationItem, NotificationKind, StreamEnd, VideoCodec, VideoFormat, VideoSink,
};
pub use vault::SecretVault;

uniffi::setup_scaffolding!();
