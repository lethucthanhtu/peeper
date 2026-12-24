//! Types and pure helpers that the core and the screens share. The core must not depend on the
//! UI (ADR-0089), so nothing here may import the UI module or its toolkit.

pub(crate) mod alarm_open;
pub mod cloud;
pub(crate) mod lan_secret;
pub mod pages;
pub mod playback_day;
pub mod playback_seek;
pub(crate) mod replay;
pub mod tile_offers;
pub mod tile_source;
