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
//! - [`maintenance`]: `device.reboot` and `device.storage`.
//! - [`playback`]: `playback.list` for cloud recordings.
//! - [`ptz`]: continuous PTZ operations, safety auto-stop, and collection points.
//! - [`rpc`]: protocol 1.3 handlers on top of `camdeck-bridge-sdk`.
//! - [`session`]: account credentials, token caching, retry, and lifecycle.
//! - [`settings`]: quick settings via `settings.get` and `settings.set`.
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

/// Runs this bridge against the real cloud over any byte streams, for hosts that link it as a
/// library instead of spawning the executable (mobile). Returns when the host closes the input
/// or sends `exit`.
pub async fn serve_embedded<R, W>(reader: R, writer: W, data_dir: std::path::PathBuf)
where
    R: tokio::io::AsyncRead + Unpin + Send,
    W: tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    use crate::api::client::{HttpApi, install_crypto_provider};
    use crate::rpc::{ServeOpts, serve};

    install_crypto_provider();
    let api = match HttpApi::new() {
        Ok(api) => std::sync::Arc::new(api),
        Err(e) => {
            log::log(
                "error",
                "startup failed",
                serde_json::json!({"error": e.to_string()}),
            );
            return;
        }
    };
    let opts = ServeOpts {
        fake: false,
        data_dir: Some(data_dir),
    };
    serve(reader, writer, api, opts).await;
}
