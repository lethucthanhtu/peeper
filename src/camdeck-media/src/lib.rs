//! CamDeck media: RTSP sessions, decode (D3D11VA or CPU) and snapshots.
#![deny(unsafe_code)]

#[allow(unsafe_code)]
pub mod audio;
#[allow(unsafe_code)]
pub mod d3d;
#[allow(unsafe_code)]
pub mod device_manager;
#[allow(unsafe_code)]
pub mod ffmpeg_check;
pub mod path;
#[allow(unsafe_code)]
pub mod pipeline;
#[allow(unsafe_code)]
pub mod recorder;
#[allow(unsafe_code)]
pub mod runner;
#[allow(unsafe_code)]
pub mod secret;
pub mod select;
pub mod session;
#[allow(unsafe_code)]
pub mod talk;
#[allow(unsafe_code)]
pub mod snapshot;
