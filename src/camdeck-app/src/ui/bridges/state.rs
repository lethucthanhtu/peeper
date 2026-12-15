//! The bridges dialog state: discovered rows, login buffers and captcha cache.

use super::*;

/// The log file to point the user at when a bridge was disabled after repeated crashes.
pub(super) fn log_path_if_disabled(
    logs: &Path,
    id: &str,
    s: Option<BridgeState>,
) -> Option<PathBuf> {
    (s == Some(BridgeState::Disabled)).then(|| logs.join(format!("bridge-{id}.log")))
}

pub(super) fn state_label(s: Option<BridgeState>) -> String {
    use i18n::Key;
    match s {
        None => i18n::t(Key::BridgeStateNotRunning).to_owned(),
        Some(BridgeState::Starting) => i18n::t(Key::BridgeStateStarting).to_owned(),
        Some(BridgeState::Running) => i18n::t(Key::BridgeStateRunning).to_owned(),
        Some(BridgeState::Incompatible) => i18n::t(Key::BridgeStateIncompatible).to_owned(),
        Some(BridgeState::Crashed) => i18n::t(Key::BridgeStateCrashed).to_owned(),
        Some(BridgeState::Backoff(d)) => i18n::bridge_backoff(d.as_secs()),
        Some(BridgeState::Disabled) => i18n::t(Key::BridgeStateDisabled).to_owned(),
    }
}

#[derive(Clone)]
pub(super) struct Row {
    pub(super) id: String,
    /// The manifest's `display_name`.
    pub(super) name: String,
    pub(super) version: String,
    pub(super) login: LoginKind,
}

/// The label of the main sign-in entry: the bridge's name when exactly one installed bridge
/// has accounts, a generic label otherwise.
pub(super) fn sign_in_label(rows: &[Row]) -> String {
    let mut with_accounts = rows.iter().filter(|r| r.login.has_accounts());
    match (with_accounts.next(), with_accounts.next()) {
        (Some(only), None) => i18n::sign_in_to(&only.name),
        _ => i18n::sign_in_cloud().to_owned(),
    }
}

pub(super) fn scan(root: &Path) -> Vec<Row> {
    discover(root, &|_| true)
        .into_iter()
        .map(|m| Row {
            id: m.id,
            name: m.display_name,
            version: m.version,
            login: m.login,
        })
        .collect()
}

#[derive(Default)]
pub struct BridgesState {
    pub(super) rows: Option<Vec<Row>>,
    pub(super) buffers: HashMap<String, HashMap<String, String>>,
    pub(super) focus_first: bool,
    pub(super) focused_login: HashMap<String, String>,
    pub(super) captcha: HashMap<String, CaptchaTexture>,
    /// The account that is being asked "sign out?", if any.
    pub(super) sign_out: Option<PendingSignOut>,
    /// Focus Cancel on the next frame (the question just opened).
    pub(super) focus_cancel: bool,
    /// Accounts whose sign-in notice the user put off with "Later" during this run.
    pub(super) notice_later: std::collections::HashSet<String>,
}

impl std::fmt::Debug for BridgesState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BridgesState")
            .field("rows", &self.rows.as_ref().map(Vec::len))
            .field("buffers", &"<redacted>")
            .finish()
    }
}

impl BridgesState {
    /// The label of the empty-state sign-in button; scans `root` once, like the dialog.
    pub fn sign_in_label(&mut self, root: &Path) -> String {
        sign_in_label(self.rows.get_or_insert_with(|| scan(root)))
    }

    /// The installed bridges for the sidebar: id, name and whether they sign in to an account.
    pub fn infos(&mut self, root: &Path) -> Vec<crate::ui::side_bridges::BridgeInfo> {
        self.rows
            .get_or_insert_with(|| scan(root))
            .iter()
            .map(|r| crate::ui::side_bridges::BridgeInfo {
                id: r.id.clone(),
                name: r.name.clone(),
                needs_account: r.login.has_accounts(),
            })
            .collect()
    }

    /// The dialog opens: focus its first field, and drop a sign-out question left from last time.
    pub fn request_focus(&mut self) {
        self.focus_first = true;
        self.sign_out = None;
        self.focus_cancel = false;
    }

    pub(super) fn forget_login(&mut self, bridge_id: &str) {
        self.focused_login.remove(bridge_id);
        self.captcha.remove(bridge_id);
    }

    pub fn clear_buffers(&mut self) {
        for fields in self.buffers.values_mut() {
            for value in fields.values_mut() {
                value.clear();
            }
        }
        self.buffers.clear();
        self.focused_login.clear();
        self.captcha.clear();
        self.sign_out = None;
    }
}
