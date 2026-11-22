//! Owner: T9. WS-Security UsernameToken digest.

use std::time::{Duration, SystemTime};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use camdeck_core::secret::SecretString;
use secrecy::ExposeSecret;
use sha1::{Digest, Sha1};
use time::OffsetDateTime;
use time::macros::format_description;

use super::soap::xml_escape;

const PASSWORD_DIGEST: &str = "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-username-token-profile-1.0#PasswordDigest";
const BASE64_BINARY: &str = "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-soap-message-security-1.0#Base64Binary";
const WSSE_NS: &str =
    "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd";
const WSU_NS: &str =
    "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd";

/// `base64(sha1(nonce + created + password))`.
pub fn password_digest(nonce: &[u8], created: &str, password: &str) -> String {
    let mut h = Sha1::new();
    h.update(nonce);
    h.update(created.as_bytes());
    h.update(password.as_bytes());
    B64.encode(h.finalize())
}

/// Formats a time as the UTC `xs:dateTime` used by `wsu:Created`.
fn created(now_device: SystemTime) -> String {
    let fmt = format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]Z");
    OffsetDateTime::from(now_device)
        .format(&fmt)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_owned())
}

/// The `wsse:Security` header with a PasswordDigest UsernameToken. The secret itself never
/// appears in the output; `now_device` should already be corrected with [`ClockOffset`].
pub fn username_token(
    user: &str,
    secret: &SecretString,
    now_device: SystemTime,
    nonce: [u8; 16],
) -> String {
    let created = created(now_device);
    let digest = password_digest(&nonce, &created, secret.expose_secret());
    format!(
        concat!(
            r#"<wsse:Security s:mustUnderstand="1" xmlns:wsse="{wsse}" xmlns:wsu="{wsu}">"#,
            "<wsse:UsernameToken>",
            "<wsse:Username>{user}</wsse:Username>",
            r#"<wsse:Password Type="{pd}">{digest}</wsse:Password>"#,
            r#"<wsse:Nonce EncodingType="{b64}">{nonce}</wsse:Nonce>"#,
            "<wsu:Created>{created}</wsu:Created>",
            "</wsse:UsernameToken>",
            "</wsse:Security>"
        ),
        wsse = WSSE_NS,
        wsu = WSU_NS,
        user = xml_escape(user),
        pd = PASSWORD_DIGEST,
        digest = digest,
        b64 = BASE64_BINARY,
        nonce = B64.encode(nonce),
        created = created,
    )
}

/// Difference between the device clock and the local clock, from GetSystemDateAndTime.
/// ONVIF devices reject tokens whose `Created` is far from their own clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClockOffset {
    ahead: Duration,
    behind: Duration,
}

impl ClockOffset {
    pub fn from_device(device_time: SystemTime, local_now: SystemTime) -> Self {
        match device_time.duration_since(local_now) {
            Ok(ahead) => ClockOffset {
                ahead,
                behind: Duration::ZERO,
            },
            Err(e) => ClockOffset {
                ahead: Duration::ZERO,
                behind: e.duration(),
            },
        }
    }

    /// The device's current time, given the local time.
    pub fn apply(&self, local_now: SystemTime) -> SystemTime {
        let t = local_now.checked_add(self.ahead).unwrap_or(local_now);
        t.checked_sub(self.behind).unwrap_or(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_core::secret::SecretString;
    use std::time::{Duration, UNIX_EPOCH};

    // ONVIF Application Programmer's Guide example: nonce (base64)
    // "LKqI6G/AikKCQrN0zqZFlg==", created "2010-09-16T07:50:45Z",
    // password "userpassword" -> digest "tuOSpGlFlIXsozq4HFNeeGeFLEI=".
    const NONCE: [u8; 16] = [
        0x2c, 0xaa, 0x88, 0xe8, 0x6f, 0xc0, 0x8a, 0x42, 0x82, 0x42, 0xb3, 0x74, 0xce, 0xa6, 0x45,
        0x96,
    ];
    const CREATED_UNIX: u64 = 1_284_623_445;

    #[test]
    fn password_digest_known_vector() {
        assert_eq!(
            password_digest(&NONCE, "2010-09-16T07:50:45Z", "userpassword"),
            "tuOSpGlFlIXsozq4HFNeeGeFLEI="
        );
        let xml = username_token(
            "admin",
            &SecretString::from("userpassword"),
            UNIX_EPOCH + Duration::from_secs(CREATED_UNIX),
            NONCE,
        );
        assert!(xml.contains("<wsse:Username>admin</wsse:Username>"));
        assert!(xml.contains(">tuOSpGlFlIXsozq4HFNeeGeFLEI=</wsse:Password>"));
        assert!(xml.contains(">LKqI6G/AikKCQrN0zqZFlg==</wsse:Nonce>"));
        assert!(xml.contains("<wsu:Created>2010-09-16T07:50:45Z</wsu:Created>"));
        assert!(!xml.contains("userpassword"));
    }

    #[test]
    fn username_is_xml_escaped() {
        let xml = username_token(
            "a<b&c",
            &SecretString::from("FAKE-CODE-123"),
            UNIX_EPOCH,
            [0; 16],
        );
        assert!(xml.contains("<wsse:Username>a&lt;b&amp;c</wsse:Username>"));
        assert!(!xml.contains("FAKE-CODE-123"));
    }

    #[test]
    fn clock_offset_applied() {
        let local = UNIX_EPOCH + Duration::from_secs(CREATED_UNIX);
        let device = local + Duration::from_secs(120);
        let off = ClockOffset::from_device(device, local);
        let later = local + Duration::from_secs(5);
        assert_eq!(off.apply(later), later + Duration::from_secs(120));
        let xml = username_token(
            "admin",
            &SecretString::from("FAKE-CODE-123"),
            off.apply(local),
            NONCE,
        );
        assert!(xml.contains("<wsu:Created>2010-09-16T07:52:45Z</wsu:Created>"));

        let behind = ClockOffset::from_device(local - Duration::from_secs(30), local);
        assert_eq!(behind.apply(local), local - Duration::from_secs(30));
        assert_eq!(ClockOffset::default().apply(local), local);
    }
}
