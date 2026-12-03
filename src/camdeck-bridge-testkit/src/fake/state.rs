//! Owner: T8. The fake bridge's fixture and mutable session state.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use serde::Deserialize;

/// The token `login.submit` hands out and `account.connect` accepts, unless the fixture
/// overrides it.
pub const DEFAULT_TOKEN: &str = "FAKE-TOKEN";

/// The token `$/fake.refreshCredentials` rotates to.
pub const REFRESHED_TOKEN: &str = "FAKE-TOKEN-2";

/// Vendor ids of the two simulated cameras, without the `fake:` prefix.
pub const CAM_PTZ: &str = "CAM-0001";
/// The camera with live video only.
pub const CAM_LIVE_ONLY: &str = "CAM-0002";

/// Why a fixture could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum FixtureError {
    /// The file could not be read.
    #[error("cannot read fixture: {0}")]
    Io(#[from] std::io::Error),
    /// The file is not a valid fixture.
    #[error("invalid fixture: {0}")]
    Json(#[from] serde_json::Error),
}

/// `tests/fixtures/fake-account.json`: the account the fake simulates.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fixture {
    /// Account id that `login.submit` completes with.
    pub account_id: String,
    /// Login field values `login.submit` must receive.
    pub fields: BTreeMap<String, String>,
    /// Stream URLs per vendor device id and stream name.
    #[serde(default)]
    pub streams: BTreeMap<String, BTreeMap<String, String>>,
    /// Token issued on login and accepted on connect. Defaults to [`DEFAULT_TOKEN`].
    #[serde(default = "default_token")]
    pub token: String,
}

fn default_token() -> String {
    DEFAULT_TOKEN.to_owned()
}

impl Default for Fixture {
    /// Same content as `tests/fixtures/fake-account.json`.
    #[allow(clippy::expect_used, reason = "the built-in fixture is a constant")]
    fn default() -> Self {
        Self::from_json(
            r#"{"accountId":"acc-1","fields":{"username":"fake-user","password":"FAKE-PASSWORD"},"streams":{"CAM-0001":{"main":"rtsp://127.0.0.1:8554/fake1-main","sub":"rtsp://127.0.0.1:8554/fake1-sub"}}}"#,
        )
        .expect("built-in fixture is valid")
    }
}

impl Fixture {
    /// Parses a fixture from JSON text.
    pub fn from_json(text: &str) -> Result<Self, FixtureError> {
        Ok(serde_json::from_str(text)?)
    }

    /// Reads and parses a fixture file.
    pub fn load(path: &Path) -> Result<Self, FixtureError> {
        Self::from_json(&std::fs::read_to_string(path)?)
    }

    /// The URL of `stream` on vendor device `vendor_id`, from the fixture or a placeholder.
    pub fn stream_url(&self, vendor_id: &str, stream: &str) -> String {
        self.streams
            .get(vendor_id)
            .and_then(|s| s.get(stream))
            .cloned()
            .unwrap_or_else(|| {
                format!(
                    "rtsp://127.0.0.1:8554/{}-{stream}",
                    vendor_id.to_ascii_lowercase()
                )
            })
    }
}

/// A simulated camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FakeDevice {
    /// Vendor id, without the `fake:` prefix.
    pub vendor_id: &'static str,
    /// Display name.
    pub name: &'static str,
    /// Stream names.
    pub streams: &'static [&'static str],
    /// Whether the camera supports continuous PTZ.
    pub ptz: bool,
}

/// The two cameras every fake account has.
pub const DEVICES: [FakeDevice; 2] = [
    FakeDevice {
        vendor_id: CAM_PTZ,
        name: "Fake camera 1",
        streams: &["main", "sub"],
        ptz: true,
    },
    FakeDevice {
        vendor_id: CAM_LIVE_ONLY,
        name: "Fake camera 2",
        streams: &["main"],
        ptz: false,
    },
];

/// Finds a device by its wire id (`fake:<vendorId>`).
pub fn device(wire_id: &str) -> Option<&'static FakeDevice> {
    let vendor_id = wire_id.strip_prefix("fake:")?;
    DEVICES.iter().find(|d| d.vendor_id == vendor_id)
}

/// PTZ motion of one device.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PtzMotion {
    /// Whether the simulated head is moving.
    pub moving: bool,
    /// Bumped by every move and stop, so a stale safety timer does nothing.
    pub generation: u64,
}

/// Mutable state of one fake bridge session.
#[derive(Debug)]
pub struct State {
    /// The simulated account.
    pub fixture: Fixture,
    /// Tokens `account.connect` accepts.
    pub valid_tokens: BTreeSet<String>,
    /// Open login attempts.
    pub logins: BTreeSet<String>,
    /// Open stream sessions.
    pub sessions: BTreeSet<String>,
    /// PTZ motion per wire device id.
    pub ptz: HashMap<String, PtzMotion>,
    /// Accounts whose delayed connect (`--connect-delay-ms`) has finished.
    pub connected: BTreeSet<String>,
    next_login: u64,
    next_session: u64,
}

impl State {
    /// Fresh state for `fixture`.
    pub fn new(fixture: Fixture) -> Self {
        let valid_tokens = BTreeSet::from([fixture.token.clone()]);
        Self {
            fixture,
            valid_tokens,
            logins: BTreeSet::new(),
            sessions: BTreeSet::new(),
            ptz: HashMap::new(),
            connected: BTreeSet::new(),
            next_login: 0,
            next_session: 0,
        }
    }

    /// Starts a login attempt and returns its id (`l1`, `l2`, ...).
    pub fn new_login(&mut self) -> String {
        self.next_login += 1;
        let id = format!("l{}", self.next_login);
        self.logins.insert(id.clone());
        id
    }

    /// Opens a stream session and returns its id (`s-1`, `s-2`, ...).
    pub fn new_session(&mut self) -> String {
        self.next_session += 1;
        let id = format!("s-{}", self.next_session);
        self.sessions.insert(id.clone());
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_fixture_matches_the_fixture_file() {
        let file =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fake-account.json");
        assert_eq!(Fixture::load(&file).unwrap(), Fixture::default());
        assert_eq!(Fixture::default().token, DEFAULT_TOKEN);
    }

    /// BR-14: the password must differ from the token, or the leak check (Check 8) cannot
    /// tell a leaked password from a leaked token.
    #[test]
    fn password_differs_from_token() {
        let f = Fixture::default();
        assert_eq!(f.fields["password"], "FAKE-PASSWORD");
        assert_ne!(f.fields["password"], f.token);
        assert!(!f.token.contains(&f.fields["password"]));
        assert!(!f.fields["password"].contains(&f.token));
    }

    #[test]
    fn stream_url_falls_back_to_a_placeholder() {
        let f = Fixture::default();
        assert_eq!(
            f.stream_url(CAM_PTZ, "sub"),
            "rtsp://127.0.0.1:8554/fake1-sub"
        );
        assert_eq!(
            f.stream_url(CAM_LIVE_ONLY, "main"),
            "rtsp://127.0.0.1:8554/cam-0002-main"
        );
    }

    #[test]
    fn ids_count_up() {
        let mut s = State::new(Fixture::default());
        assert_eq!(s.new_login(), "l1");
        assert_eq!(s.new_login(), "l2");
        assert_eq!(s.new_session(), "s-1");
        assert!(device("fake:CAM-0002").is_some_and(|d| !d.ptz));
        assert!(device("CAM-0001").is_none());
    }
}
