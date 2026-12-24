//! UI: bridges.
//!
//! One row per bridge manifest: enable switch, state, accounts and the login form.
//!
//! Secrets typed in the login form live in dialog memory only until Submit or Cancel, then they
//! are moved into the message (or dropped) and the buffers are emptied.

mod account;
#[cfg(test)]
mod kittest_tests;
mod login;
mod model;
pub(crate) mod notice;
mod state;
#[cfg(test)]
mod tests;
pub(crate) mod tile_hint;
mod view;

use self::account::*;
pub use self::login::*;
pub use self::model::*;
pub use self::state::*;
pub use self::view::*;
pub(crate) use crate::ports::replay;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Arc;

use eframe::egui::{self, RichText};
use secrecy::SecretString;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use camdeck_bridge::host::manifest::{LoginKind, discover};
use camdeck_bridge::host::supervisor::BridgeState;
use camdeck_bridge::host::{FieldKind, LoginImage, LoginStep};
use camdeck_config::model::CameraConfig;
use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use camdeck_core::sync::lock;

use super::icons::Icon;
use super::theme::{self, ButtonKind, DialogAction, StatusTone, space};
use super::{DialogContext, modal};
use crate::i18n;
use crate::state::{AccountOp, AppState, Msg};
use crate::wiring::serials_match;
