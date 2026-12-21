//! The developer-preview gate. The 2D map screen (ADR-0078) and its build pipeline ship only in
//! builds made with the `preview` cargo feature; a release build hides their entries and its
//! reducer refuses the messages that would open the map or start a build.
//!
//! The gate is a runtime value ([`AppState::preview`](super::AppState::preview), set from
//! [`PREVIEW`]), not `#[cfg]`, so both paths compile in every build and tests can check both.

use super::Msg;
use crate::build3d::Build3dMsg;
use crate::sitemap::SitemapMsg;

/// True in builds made with `--features preview` (developer builds).
pub const PREVIEW: bool = cfg!(feature = "preview");

/// Whether `msg` opens the map screen or starts its scan and build pipeline (2D or 3D), so a
/// build without preview features must drop it.
pub(super) fn needs_preview(msg: &Msg) -> bool {
    matches!(
        msg,
        Msg::OpenMap
            | Msg::ToggleMap
            | Msg::Sitemap(
                SitemapMsg::StartBuild
                    | SitemapMsg::ForgetLearned
                    | SitemapMsg::SweepThenBuild(_)
                    | SitemapMsg::RetryInDaylight
                    | SitemapMsg::DaylightDue(_)
                    | SitemapMsg::Build3d(Build3dMsg::Check | Build3dMsg::Start)
            )
    )
}
