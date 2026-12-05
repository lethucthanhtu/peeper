//! The EZVIZ account bridge for camdeck (camdeck-bridge/1 over stdio).
//!
//! It signs in to the EZVIZ cloud, lists the account's cameras, drives cloud PTZ and presets,
//! and opens remote live video and SD-card playback by supervising the `ezviz-cas.exe` helper
//! (video goes to the core over a named pipe). It has no snapshots. The account API runs over
//! HTTPS from this crate (rustls with the ring provider, ADR-0012); the helper makes its own
//! cloud calls through WinHTTP.
//!
//! - [`alarms`]: per-account alarm cache, vendor-kind classification, poll backoff.
//! - [`rpc`]: the protocol handlers on `camdeck-bridge-sdk`, [`rpc::serve`].
//! - [`stream`]: live and playback sessions, helper supervision.
//! - [`fake_helper`]: the stand-in for the helper used by `--fake` mode and the tests.
//! - [`session`]: sign-in, sessions, refresh, device polling.
//! - [`controls`]: quick controls (privacy, tracking, alarm light, siren, flip) as settings.
//! - [`maintenance`]: `device.reboot` and `device.storage`, the actions that do not fit `settings.*`.
//! - [`devices`]: per-account device lists and de-duplication.
//! - [`ids`]: device ids and camera serials.
//! - [`errors`]: cloud errors as RPC errors.
//! - [`ptz`]: cloud PTZ with a mandatory stop.
//! - [`api`]: the cloud behind a trait, with an HTTP and an in-memory implementation.
//! - [`log`]: JSON log lines on stderr (re-exported from `camdeck-bridge-sdk`).

pub mod alarms;
pub mod api;
pub mod controls;
pub mod devices;
pub mod errors;
pub mod fake_helper;
pub mod ids;
pub mod maintenance;
pub use camdeck_bridge_sdk::log;
pub mod ptz;
pub mod rpc;
pub mod session;
pub mod stream;

/// Runs this bridge against the real cloud over any byte streams, for hosts that link it as a
/// library instead of spawning the executable (mobile). Returns when the host closes the input
/// or sends `exit`.
pub async fn serve_embedded<R, W>(reader: R, writer: W, data_dir: std::path::PathBuf)
where
    R: tokio::io::AsyncRead + Unpin + Send,
    W: tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    use crate::api::http::{HttpApi, install_crypto_provider};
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
        // The media helper is a Windows executable; without it live video and playback
        // answer "not supported".
        helper: None,
    };
    serve(reader, writer, api, opts).await;
}
