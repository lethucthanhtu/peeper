//! Bridges: turning a vendor bridge on and its account sign-in.

use super::effect::Effect;
use super::msg::Msg;
use super::{AppState, unrouted};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountOp {
    Connect,
    Disconnect,
    Logout,
}

/// Turns bridges on and forwards their account steps.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::BridgeEnable(bridge, on) => {
            state
                .settings
                .bridges
                .entry(bridge.clone())
                .or_default()
                .enabled = on;
            vec![Effect::SaveConfig, Effect::BridgeEnable(bridge, on)]
        }
        Msg::BridgeLoginStart(b) => vec![Effect::BridgeLoginStart(b)],
        Msg::BridgeLoginSubmit(b, fields) => vec![Effect::BridgeLoginSubmit(b, fields)],
        Msg::BridgeLoginCancel(b) => vec![Effect::BridgeLoginCancel(b)],
        Msg::BridgeAccount(b, account, op) => vec![Effect::BridgeAccount(b, account, op)],
        Msg::BridgeRetry(b) => vec![Effect::BridgeRetry(b)],
        other => unrouted(other),
    }
}

/// Human-friendly, non-sensitive display label for a cloud bridge provider id.
pub(super) fn bridge_display_label(provider: &str) -> String {
    match provider.to_ascii_lowercase().as_str() {
        "ezviz" => "EZVIZ".to_owned(),
        "imou" => "Imou".to_owned(),
        "dahua" => "Dahua".to_owned(),
        "hikvision" => "Hikvision".to_owned(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => crate::i18n::t(crate::i18n::Key::SourceCloud).to_owned(),
            }
        }
    }
}
