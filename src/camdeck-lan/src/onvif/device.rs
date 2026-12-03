//! Owner: T14. ONVIF device service: information, services and capabilities.

use camdeck_core::error::Error;

use super::OnvifClient;
use super::parse::{DeviceInfoXml, Services, parse_device_info, parse_services};
use super::soap::{self, DEVICE_NS};

impl OnvifClient {
    pub async fn get_device_information(&self) -> Result<DeviceInfoXml, Error> {
        let url = self.device_url.clone();
        let bytes = self.call(&url, &soap::get_device_information()).await?;
        parse_device_info(&bytes)
    }

    /// Media2, Media and PTZ addresses, rebased onto the configured host. GetServices is
    /// tried first, then GetCapabilities. Cached after the first success.
    pub async fn services(&self) -> Result<&Services, Error> {
        self.services.get_or_try_init(|| self.load_services()).await
    }

    async fn load_services(&self) -> Result<Services, Error> {
        let url = self.device_url.clone();
        let mut found = match self.call(&url, &soap::get_services()).await {
            Ok(b) => parse_services(&b),
            Err(e) if is_fatal(&e) => return Err(e),
            Err(_) => Services::default(),
        };
        if found == Services::default() {
            let body = format!(
                r#"<tds:GetCapabilities xmlns:tds="{DEVICE_NS}"><tds:Category>All</tds:Category></tds:GetCapabilities>"#
            );
            found = match self.call(&url, &body).await {
                Ok(b) => parse_services(&b),
                Err(e) if is_fatal(&e) => return Err(e),
                Err(_) => Services::default(),
            };
        }
        let rebase = |u: Option<url::Url>| u.and_then(|u| self.rebase(u.as_str()).ok());
        Ok(Services {
            media2: rebase(found.media2),
            media: rebase(found.media),
            ptz: rebase(found.ptz),
            analytics: rebase(found.analytics),
        })
    }
}

/// Errors that say the device (or the secret store) cannot be used right now, as opposed
/// to "this operation is not implemented".
pub(crate) fn is_fatal(e: &Error) -> bool {
    matches!(
        e,
        Error::Timeout
            | Error::Offline { .. }
            | Error::Auth { .. }
            | Error::SecretStoreUnavailable(_)
    )
}
