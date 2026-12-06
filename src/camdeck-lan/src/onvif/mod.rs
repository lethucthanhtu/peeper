//! ONVIF client over SOAP with WS-Security.
//!
//! One [`OnvifClient`] talks to one device. Every call is bounded by the client timeout,
//! so a hanging camera never blocks another. Authentication tries a WS-Security
//! UsernameToken first and falls back to HTTP Digest on a 401; once Digest worked the
//! client stays on it. Service addresses reported by the device are rebased onto the
//! configured host, so credentials only ever go to the address the user entered.

pub mod analytics;
pub mod device;
pub mod media;
pub mod parse;
pub mod ptz;
pub mod soap;
pub mod wsse;

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use camdeck_core::error::Error;
use camdeck_core::secret::{SecretError, SecretString};
use camdeck_core::traits::BoxFuture;
use diqwest::WithDigestAuth;
use reqwest::header::CONTENT_TYPE;
use reqwest::{RequestBuilder, Response, StatusCode};
use secrecy::ExposeSecret;
use tokio::sync::OnceCell;
use url::Url;

use self::parse::{Services, check_xaddr, parse_fault, parse_system_time};
use self::wsse::ClockOffset;

/// Bound on one ONVIF call, including the clock sync and the Digest round trips.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);
/// Device-side safety net sent with every `ContinuousMove`.
pub const PTZ_MOVE_TIMEOUT: Duration = Duration::from_secs(1);
/// Largest SOAP response accepted.
pub(crate) const MAX_SOAP_BYTES: usize = 1024 * 1024;
const SOAP_CONTENT_TYPE: &str = "application/soap+xml; charset=utf-8";

/// Reads the device secret on demand, so it is held only for the duration of a call.
pub type SecretSource =
    Arc<dyn Fn() -> BoxFuture<'static, Result<SecretString, SecretError>> + Send + Sync>;

pub struct OnvifClient {
    http: reqwest::Client,
    device_url: Url,
    user: Option<String>,
    secret: SecretSource,
    timeout: Duration,
    clock: OnceCell<ClockOffset>,
    digest: AtomicBool,
    services: OnceCell<Services>,
    /// Whether the PTZ node has a zoom space; read once with `GetNodes`.
    ptz_zoom: OnceCell<bool>,
    /// Whether `GetStatus` reports a usable position; probed once per session.
    ptz_position: OnceCell<bool>,
}

impl fmt::Debug for OnvifClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OnvifClient")
            .field("host", &self.device_url.host_str())
            .field("port", &self.device_url.port_or_known_default())
            .field("digest", &self.digest.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl OnvifClient {
    /// `device_url` is the device service address (`http://host:port/onvif/device_service`).
    /// HTTPS gives `NotSupported { Live }` before any request is made.
    pub fn new(
        device_url: Url,
        user: Option<String>,
        secret: SecretSource,
        timeout: Duration,
    ) -> Result<Self, Error> {
        let device_url = check_xaddr(device_url.as_str())?;
        let http = reqwest::Client::builder()
            .timeout(timeout)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| Error::Internal(format!("HTTP client: {}", e.without_url())))?;
        Ok(Self {
            http,
            device_url,
            user: user.filter(|u| !u.is_empty()),
            secret,
            timeout,
            clock: OnceCell::new(),
            digest: AtomicBool::new(false),
            services: OnceCell::new(),
            ptz_zoom: OnceCell::new(),
            ptz_position: OnceCell::new(),
        })
    }

    pub fn device_url(&self) -> &Url {
        &self.device_url
    }

    /// Keeps the reported path and query of a device-supplied address but always uses the
    /// configured scheme, host and port. HTTPS addresses give `NotSupported { Live }`.
    pub(crate) fn rebase(&self, reported: &str) -> Result<Url, Error> {
        let reported = check_xaddr(reported)?;
        let mut url = self.device_url.clone();
        url.set_path(reported.path());
        url.set_query(reported.query());
        Ok(url)
    }

    /// One SOAP call: the response body of a 2xx without a fault, else the mapped error.
    pub(crate) async fn call(&self, url: &Url, body: &str) -> Result<Vec<u8>, Error> {
        tokio::time::timeout(self.timeout, self.call_inner(url, body))
            .await
            .unwrap_or(Err(Error::Timeout))
    }

    async fn call_inner(&self, url: &Url, body: &str) -> Result<Vec<u8>, Error> {
        let offset = self.clock_offset().await;
        let Some((user, secret)) = self.credentials().await? else {
            let resp = self
                .post(url, soap::envelope(None, body))
                .send()
                .await
                .map_err(map_reqwest)?;
            return finish(resp).await;
        };
        if !self.digest.load(Ordering::Acquire) {
            let nonce = *uuid::Uuid::new_v4().as_bytes();
            let header =
                wsse::username_token(&user, &secret, offset.apply(SystemTime::now()), nonce);
            let resp = self
                .post(url, soap::envelope(Some(&header), body))
                .send()
                .await
                .map_err(map_reqwest)?;
            // A 401, or an authentication fault in the body, means try HTTP Digest.
            if resp.status() != StatusCode::UNAUTHORIZED {
                match finish(resp).await {
                    Err(Error::Auth { .. }) => {}
                    other => return other,
                }
            }
            tracing::debug!("ONVIF UsernameToken rejected; trying HTTP Digest");
        }
        let resp = self
            .post(url, soap::envelope(None, body))
            .send_digest_auth((user.as_str(), secret.expose_secret()))
            .await
            .map_err(map_diqwest)?;
        if resp.status() == StatusCode::UNAUTHORIZED {
            return Err(Error::Auth { user_action: true });
        }
        self.digest.store(true, Ordering::Release);
        finish(resp).await
    }

    /// A plain GET (device snapshot), with HTTP Digest when credentials exist.
    pub(crate) async fn get(
        &self,
        url: &Url,
        max_bytes: usize,
    ) -> Result<(Option<String>, Vec<u8>), Error> {
        let work = async {
            let rb = self.http.get(url.clone());
            let resp = match self.credentials().await? {
                Some((user, secret)) => rb
                    .send_digest_auth((user.as_str(), secret.expose_secret()))
                    .await
                    .map_err(map_diqwest)?,
                None => rb.send().await.map_err(map_reqwest)?,
            };
            let status = resp.status();
            let mime = resp
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(|v| v.split(';').next().unwrap_or(v).trim().to_ascii_lowercase());
            if !status.is_success() {
                return Err(status_error(status));
            }
            Ok((mime, read_capped(resp, max_bytes).await?))
        };
        tokio::time::timeout(self.timeout, work)
            .await
            .unwrap_or(Err(Error::Timeout))
    }

    fn post(&self, url: &Url, envelope: String) -> RequestBuilder {
        self.http
            .post(url.clone())
            .header(CONTENT_TYPE, SOAP_CONTENT_TYPE)
            .body(envelope)
    }

    /// The device clock offset, from an unauthenticated GetSystemDateAndTime. Any HTTP
    /// answer is cached (an unusable one as a zero offset); a transport error uses zero
    /// for this call only.
    async fn clock_offset(&self) -> ClockOffset {
        if let Some(c) = self.clock.get() {
            return *c;
        }
        let body = soap::envelope(None, &soap::get_system_date_and_time());
        let Ok(resp) = self.post(&self.device_url, body).send().await else {
            return ClockOffset::default();
        };
        let ok = resp.status().is_success();
        let bytes = read_capped(resp, MAX_SOAP_BYTES).await.ok();
        let offset = bytes
            .filter(|_| ok)
            .and_then(|b| parse_system_time(&b).ok())
            .map(|t| ClockOffset::from_device(t, SystemTime::now()))
            .unwrap_or_default();
        let _ = self.clock.set(offset);
        offset
    }

    /// `None` when there is no user or no stored secret: the call goes out unauthenticated.
    async fn credentials(&self) -> Result<Option<(String, SecretString)>, Error> {
        let Some(user) = &self.user else {
            return Ok(None);
        };
        match (self.secret)().await {
            Ok(s) => Ok(Some((user.clone(), s))),
            Err(SecretError::NotFound) => Ok(None),
            Err(SecretError::Unavailable(m)) => Err(Error::SecretStoreUnavailable(m)),
            Err(SecretError::TooLarge) => Err(Error::Internal("stored secret is too large".into())),
        }
    }
}

async fn finish(resp: Response) -> Result<Vec<u8>, Error> {
    let status = resp.status();
    let bytes = read_capped(resp, MAX_SOAP_BYTES).await?;
    if let Some(fault) = parse_fault(&bytes) {
        return Err(fault);
    }
    if status.is_success() {
        Ok(bytes)
    } else {
        Err(status_error(status))
    }
}

fn status_error(status: StatusCode) -> Error {
    match status.as_u16() {
        401 | 403 => Error::Auth { user_action: true },
        500..=599 => Error::Offline { device: None },
        n => Error::Protocol(format!("HTTP {n}")),
    }
}

/// Reads a body of at most `max` bytes; a longer one is `Protocol("response too large")`.
pub(crate) async fn read_capped(mut resp: Response, max: usize) -> Result<Vec<u8>, Error> {
    let too_large = || Error::Protocol("response too large".into());
    if resp.content_length().is_some_and(|n| n > max as u64) {
        return Err(too_large());
    }
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(map_reqwest)? {
        if out.len() + chunk.len() > max {
            return Err(too_large());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

fn map_reqwest(e: reqwest::Error) -> Error {
    if e.is_timeout() {
        Error::Timeout
    } else if e.is_connect() {
        Error::Offline { device: None }
    } else {
        Error::Io(e.without_url().to_string())
    }
}

fn map_diqwest(e: diqwest::error::Error) -> Error {
    match e {
        diqwest::error::Error::Reqwest(e) => map_reqwest(e),
        _ => Error::Protocol("HTTP Digest challenge is invalid".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> OnvifClient {
        let secret: SecretSource = Arc::new(|| Box::pin(async { Err(SecretError::NotFound) }));
        OnvifClient::new(
            Url::parse("http://192.168.1.20:8080/onvif/device_service").unwrap(),
            Some("admin".into()),
            secret,
            DEFAULT_TIMEOUT,
        )
        .unwrap()
    }

    #[test]
    fn rebase_keeps_configured_host_and_reported_path() {
        let c = client();
        let u = c.rebase("http://10.0.0.7/onvif/Media2?x=1").unwrap();
        assert_eq!(u.as_str(), "http://192.168.1.20:8080/onvif/Media2?x=1");
        let u = c.rebase("http://u:p@10.0.0.7/snap.jpg").unwrap();
        assert_eq!(u.as_str(), "http://192.168.1.20:8080/snap.jpg");
        assert!(matches!(
            c.rebase("https://10.0.0.7/onvif/Media2"),
            Err(Error::NotSupported { .. })
        ));
    }

    #[test]
    fn status_mapping() {
        assert_eq!(
            status_error(StatusCode::UNAUTHORIZED),
            Error::Auth { user_action: true }
        );
        assert_eq!(
            status_error(StatusCode::SERVICE_UNAVAILABLE),
            Error::Offline { device: None }
        );
        assert_eq!(
            status_error(StatusCode::NOT_FOUND),
            Error::Protocol("HTTP 404".into())
        );
    }

    fn no_secret_client(server: &wiremock::MockServer) -> OnvifClient {
        let secret: SecretSource = Arc::new(|| Box::pin(async { Err(SecretError::NotFound) }));
        let url = Url::parse(&format!("{}/onvif/device_service", server.uri())).unwrap();
        OnvifClient::new(url, Some("admin".into()), secret, DEFAULT_TIMEOUT).unwrap()
    }

    #[tokio::test]
    async fn no_secret_sends_no_auth() {
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<s:Envelope xmlns:s=\"http://www.w3.org/2003/05/soap-envelope\"><s:Body/></s:Envelope>",
            ))
            .mount(&server)
            .await;
        let c = no_secret_client(&server);
        c.call(c.device_url(), &soap::get_device_information())
            .await
            .expect("an auth-less camera answers");
        let reqs = server.received_requests().await.expect("recorded");
        assert!(!reqs.is_empty());
        for r in &reqs {
            assert!(!r.headers.contains_key("authorization"), "no HTTP auth");
            let body = String::from_utf8_lossy(&r.body);
            assert!(!body.contains("UsernameToken"), "no WS-Security token");
        }
    }

    #[tokio::test]
    async fn no_secret_on_auth_camera_is_auth_error() {
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        let c = no_secret_client(&server);
        let got = c
            .call(c.device_url(), &soap::get_device_information())
            .await;
        assert_eq!(got, Err(Error::Auth { user_action: true }));
    }

    #[test]
    fn debug_hides_path_and_user() {
        let s = format!("{:?}", client());
        assert!(s.contains("192.168.1.20"));
        assert!(!s.contains("admin"));
    }
}
