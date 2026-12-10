//! CamDeck media: RTSP sessions, decode (D3D11VA or CPU) and snapshots.
//!
//! On Windows the full stack (RTSP demux, FFmpeg decode, D3D11VA, WASAPI, named-pipe
//! source) is available. On mobile (Android/iOS) only the platform-neutral pieces
//! compile: the RTSP demux (`demux`), audio types (`audio_types`), the common
//! pipe/record format (`pipe_common`), and the `live` access-unit seam used by the
//! in-process bridge (ADR-0042).
#![deny(unsafe_code)]

// Neutral — always compiled
pub(crate) mod adts;
pub mod audio_types;
pub mod demux;
#[doc(hidden)]
pub mod fuzz_support;
pub mod live;
pub mod path;
pub mod pipe_common;
pub mod secret;
pub mod select;
pub mod session;

// Windows-only
#[cfg(windows)]
#[allow(unsafe_code)]
pub mod audio;
#[cfg(windows)]
#[allow(unsafe_code)]
pub mod d3d;
#[cfg(windows)]
#[allow(unsafe_code)]
pub mod device_manager;
#[cfg(windows)]
#[allow(unsafe_code)]
pub mod ffmpeg_check;
#[cfg(windows)]
pub mod frame_after;
#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) mod pipe;
#[cfg(windows)]
#[allow(unsafe_code)]
pub mod pipeline;
#[cfg(windows)]
#[allow(unsafe_code)]
pub mod recorder;
#[cfg(windows)]
#[allow(unsafe_code)]
pub mod runner;
#[cfg(windows)]
#[allow(unsafe_code)]
pub mod snapshot;
#[cfg(windows)]
#[allow(unsafe_code)]
pub mod talk;
