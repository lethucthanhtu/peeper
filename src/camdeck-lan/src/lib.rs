//! CamDeck LAN provider: RTSP and ONVIF cameras, presets and discovery.
#![forbid(unsafe_code)]

pub mod device;
pub mod discovery;
pub mod onvif;
pub mod presets;
pub mod provider;
