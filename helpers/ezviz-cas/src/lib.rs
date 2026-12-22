//! `ezviz-cas`: the pieces of the S3 helper that do not touch the vendor DLLs, plus the
//! recovered libCASClient ABI. See docs/recon/ezviz-netstream-re.md.
//!
//! Data path: CAS data callback → [`imkh`] header → [`ps`] demux → [`nal`] parameter sets →
//! [`framing`] records on the bridge pipe (bridge-protocol §7.3).

pub mod audio_log;
#[cfg(windows)]
pub mod bridge;
#[cfg(windows)]
pub mod cas;
#[cfg(windows)]
pub mod cli;
pub mod cloud;
pub mod console;
pub mod crypto;
pub mod framing;
#[cfg(windows)]
pub mod https;
pub mod imkh;
pub mod nal;
#[cfg(windows)]
pub mod owner;
pub mod ps;
pub mod records;
pub mod redact;
pub mod report;
pub mod rtp;
pub mod sink;
pub mod stream;
pub mod urlenc;
pub mod vtm;
#[cfg(windows)]
pub mod win;
