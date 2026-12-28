//! The developer-preview gate, for features that are not finished. Today that is the 3D build of
//! the map: only builds made with the `preview` cargo feature can start it; the reducer of a
//! release build drops the messages that would. The 2D map (ADR-0078) ships in every build.
//!
//! The gate is a runtime value ([`AppState::preview`](super::AppState::preview), set from
//! [`PREVIEW`]), not `#[cfg]`, so both paths compile in every build and tests can check both.

use super::Msg;
use crate::build3d::Build3dMsg;
use crate::sitemap::SitemapMsg;

/// True in builds made with `--features preview` (developer builds).
pub const PREVIEW: bool = cfg!(feature = "preview");

/// Whether `msg` starts the 3D build or its check, so a build without preview features must
/// drop it.
pub(super) fn needs_preview(msg: &Msg) -> bool {
    matches!(
        msg,
        Msg::Sitemap(SitemapMsg::Build3d(Build3dMsg::Check | Build3dMsg::Start))
            | Msg::SetCameraAudio(..)
    )
}
