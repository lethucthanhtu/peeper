//! `ezviz-cas`: the pieces of the S3 helper that do not touch the vendor DLLs, plus the
//! recovered libCASClient ABI. See docs/recon/ezviz-netstream-re.md.
//!
//! Data path: CAS data callback → [`imkh`] header → [`ps`] demux → [`nal`] parameter sets →
//! [`framing`] records on the bridge pipe (bridge-protocol §7.3).

pub mod framing;
pub mod imkh;
pub mod nal;
pub mod ps;
pub mod console;
pub mod redact;
pub mod report;
pub mod sink;
pub mod crypto;
pub mod urlenc;
pub mod cloud;
pub mod vtm;
pub mod records;
#[cfg(windows)]
pub mod win;
#[cfg(windows)]
pub mod cas;
#[cfg(windows)]
pub mod https;
#[cfg(windows)]
pub mod cli;
#[cfg(windows)]
pub mod owner;
