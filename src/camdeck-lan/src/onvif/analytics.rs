//! ONVIF Analytics: the cell motion detection area (read only).
//!
//! The `CellMotionEngine` analytics module gives the grid (`CellLayout` rows and columns);
//! the `CellMotionDetector` rule gives the watched cells (`ActiveCells`, PackBits in base64).
//! Both live under the profile's video analytics configuration.

use camdeck_core::area::DetectionArea;
use camdeck_core::caps::CapabilityKind;
use camdeck_core::error::Error;

use super::OnvifClient;
use super::parse::{decode_active_cells, parse_active_cells, parse_cell_layout};
use super::soap;

impl OnvifClient {
    /// The cell motion area of a video analytics configuration.
    pub async fn cell_motion_area(&self, config_token: &str) -> Result<DetectionArea, Error> {
        let url = self
            .services()
            .await?
            .analytics
            .clone()
            .ok_or(Error::NotSupported {
                capability: CapabilityKind::Other,
            })?;
        let modules = self
            .call(&url, &soap::get_analytics_modules(config_token))
            .await?;
        let (rows, cols) = parse_cell_layout(&modules)?;
        let rules = self.call(&url, &soap::get_rules(config_token)).await?;
        decode_active_cells(rows, cols, &parse_active_cells(&rules)?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use camdeck_core::secret::SecretError;
    use url::Url;
    use wiremock::matchers::{body_string_contains, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::onvif::{DEFAULT_TIMEOUT, SecretSource};

    const ENV: &str = r#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:tds="http://www.onvif.org/ver10/device/wsdl" xmlns:tan="http://www.onvif.org/ver20/analytics/wsdl" xmlns:tt="http://www.onvif.org/ver10/schema"><s:Body>"#;
    const END: &str = "</s:Body></s:Envelope>";

    fn client(server: &MockServer) -> OnvifClient {
        let secret: SecretSource = Arc::new(|| Box::pin(async { Err(SecretError::NotFound) }));
        let url = Url::parse(&format!("{}/onvif/device_service", server.uri())).unwrap();
        OnvifClient::new(url, Some("admin".into()), secret, DEFAULT_TIMEOUT).unwrap()
    }

    async fn answer(server: &MockServer, url_path: &str, needle: &str, body: String) {
        Mock::given(method("POST"))
            .and(path(url_path))
            .and(body_string_contains(needle))
            .respond_with(ResponseTemplate::new(200).set_body_string(body))
            .mount(server)
            .await;
    }

    async fn services(server: &MockServer, with_analytics: bool) {
        let analytics = if with_analytics {
            "<tds:Service><tds:Namespace>http://www.onvif.org/ver20/analytics/wsdl</tds:Namespace><tds:XAddr>http://192.0.2.10/onvif/Analytics</tds:XAddr></tds:Service>"
        } else {
            ""
        };
        answer(
            server,
            "/onvif/device_service",
            "GetServices",
            format!(
                "{ENV}<tds:GetServicesResponse><tds:Service><tds:Namespace>http://www.onvif.org/ver10/media/wsdl</tds:Namespace><tds:XAddr>http://192.0.2.10/onvif/Media</tds:XAddr></tds:Service>{analytics}</tds:GetServicesResponse>{END}"
            ),
        )
        .await;
    }

    #[tokio::test]
    async fn reads_the_cell_motion_area() {
        let server = MockServer::start().await;
        services(&server, true).await;
        answer(
            &server,
            "/onvif/Analytics",
            "GetAnalyticsModules",
            format!(
                r#"{ENV}<tan:GetAnalyticsModulesResponse><tan:AnalyticsModule Name="M" Type="tt:CellMotionEngine"><tt:Parameters><tt:ElementItem Name="Layout"><tt:CellLayout Columns="4" Rows="3"/></tt:ElementItem></tt:Parameters></tan:AnalyticsModule></tan:GetAnalyticsModulesResponse>{END}"#
            ),
        )
        .await;
        answer(
            &server,
            "/onvif/Analytics",
            "GetRules",
            format!(
                r#"{ENV}<tan:GetRulesResponse><tan:Rule Name="R" Type="tt:CellMotionDetector"><tt:Parameters><tt:SimpleItem Name="ActiveCells" Value="AcPw"/></tt:Parameters></tan:Rule></tan:GetRulesResponse>{END}"#
            ),
        )
        .await;
        let area = client(&server).cell_motion_area("VA<1>").await.unwrap();
        assert_eq!((area.rows(), area.cols()), (3, 4));
        assert_eq!(area.cells_string(), "110000111111");
        let reqs = server.received_requests().await.unwrap();
        let rules = reqs
            .iter()
            .map(|r| String::from_utf8_lossy(&r.body).into_owned())
            .find(|b| b.contains("GetRules"))
            .unwrap();
        assert!(rules.contains("VA&lt;1&gt;"), "the token is escaped");
    }

    #[tokio::test]
    async fn no_analytics_service_is_not_supported() {
        let server = MockServer::start().await;
        services(&server, false).await;
        assert!(matches!(
            client(&server).cell_motion_area("VA1").await,
            Err(Error::NotSupported { .. })
        ));
    }
}
