//! The Imou Open Platform account bridge for CamDeck (camdeck-bridge/1 over stdio).
//!
//! Signs in to the Imou Open Platform (`openapi.easy4ip.com`), lists cameras, drives cloud PTZ
//! and collection points, manages camera settings (privacy, siren, alarm light, night vision,
//! status LED, tracking), queries alarms with quota-aware backoff, and resolves local RTSP
//! live stream descriptors.
//!
//! - [`alarms`]: alarm caching, classification, and budget-aware polling.
//! - [`api`]: Imou Open Platform API abstraction (signing, HTTP client, and fake fixture).
//! - [`devices`]: device discovery and capability v2 mapping.
//! - [`ptz`]: continuous PTZ operations, safety auto-stop, and collection points.
//! - [`rpc`]: protocol 1.2 handlers on top of `camdeck-bridge-sdk`.
//! - [`session`]: account credentials, token caching, retry, and lifecycle.
//! - [`settings`]: quick settings via protocol 1.2 `settings.get` and `settings.set`.
//! - [`stream`]: RTSP stream descriptor resolution.

pub mod alarms;
pub mod api;
pub mod devices;
pub mod maintenance;
pub mod playback;
pub mod ptz;
pub mod rpc;
pub mod session;
pub mod settings;
pub mod stream;

pub use camdeck_bridge_sdk::log;
