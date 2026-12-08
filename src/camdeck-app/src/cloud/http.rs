//! The HTTP seam of the sync client: one request in, status and body out. The real one is
//! WinHTTP (`super::winhttp`); tests use an in-process fake of the backend.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
        }
    }
}

/// The Postgres schema that holds Peeper's tables and RPCs (ADR-0051). Peeper may share a
/// Supabase project with other apps, so every PostgREST call names this schema with a profile
/// header instead of falling back to the project's default schema.
pub const DB_SCHEMA: &str = "peeper";

/// One request to the sync backend. `path_and_query` starts with `/`; the host comes from the
/// config the client was built with, so a request cannot go anywhere else.
#[derive(Clone)]
pub struct ApiRequest {
    pub method: Method,
    pub path_and_query: String,
    /// Extra headers besides `apikey`, `Content-Type` and `Accept`, e.g. `Authorization`.
    pub headers: Vec<(&'static str, String)>,
    pub body: Option<String>,
}

impl fmt::Debug for ApiRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.headers.iter().map(|(n, _)| *n).collect();
        f.debug_struct("ApiRequest")
            .field("method", &self.method)
            .field("path", &self.path_and_query.split('?').next())
            .field("headers", &names)
            .field("body", &self.body.as_ref().map(|b| b.len()))
            .finish()
    }
}

impl ApiRequest {
    pub fn get(path_and_query: impl Into<String>) -> ApiRequest {
        ApiRequest {
            method: Method::Get,
            path_and_query: path_and_query.into(),
            headers: Vec::new(),
            body: None,
        }
    }

    pub fn post(path_and_query: impl Into<String>, body: String) -> ApiRequest {
        ApiRequest {
            method: Method::Post,
            path_and_query: path_and_query.into(),
            headers: Vec::new(),
            body: Some(body),
        }
    }

    /// A PostgREST read of `path_and_query` (relative to `/rest/v1/`) in [`DB_SCHEMA`].
    pub fn rest_get(path_and_query: &str) -> ApiRequest {
        ApiRequest::get(format!("/rest/v1/{path_and_query}")).profile()
    }

    /// A call of the PostgREST RPC `name` in [`DB_SCHEMA`] with the JSON arguments `body`.
    pub fn rpc(name: &str, body: String) -> ApiRequest {
        ApiRequest::post(format!("/rest/v1/rpc/{name}"), body).profile()
    }

    /// Names [`DB_SCHEMA`] for PostgREST: `Accept-Profile` on reads, `Content-Profile` on
    /// writes and RPC calls.
    fn profile(mut self) -> ApiRequest {
        let name = match self.method {
            Method::Get => "Accept-Profile",
            Method::Post => "Content-Profile",
        };
        self.headers.push((name, DB_SCHEMA.to_owned()));
        self
    }

    pub fn bearer(mut self, token: &str) -> ApiRequest {
        self.headers
            .push(("Authorization", format!("Bearer {token}")));
        self
    }

    /// The value of a header added with [`ApiRequest::bearer`] and friends.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// The answer: status and body text.
#[derive(Clone)]
pub struct ApiResponse {
    pub status: u16,
    pub body: String,
}

impl fmt::Debug for ApiResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiResponse")
            .field("status", &self.status)
            .field("body_len", &self.body.len())
            .finish()
    }
}

impl ApiResponse {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// The request never got an HTTP answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetError {
    /// No connection, DNS failure or timeout.
    Offline,
    /// The TLS handshake or certificate check failed.
    Tls,
    /// The answer was larger than the client accepts.
    TooLarge,
    Other(String),
}

/// Sends requests to the configured backend. The implementation adds `apikey`, `Content-Type`
/// and `Accept`.
pub trait ApiHttp: Send + Sync {
    fn send(&self, req: &ApiRequest) -> Result<ApiResponse, NetError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_the_token_the_query_or_the_body() {
        let req = ApiRequest::post(
            "/auth/v1/token?grant_type=refresh_token",
            "{\"refresh_token\":\"rt-secret\"}".into(),
        )
        .bearer("at-secret");
        let text = format!("{req:?}");
        assert!(!text.contains("secret"), "{text}");
        assert!(!text.contains("grant_type"), "{text}");
        assert!(text.contains("/auth/v1/token"));
        assert_eq!(req.header("authorization"), Some("Bearer at-secret"));
        let res = ApiResponse {
            status: 200,
            body: "{\"access_token\":\"x-secret\"}".into(),
        };
        assert!(!format!("{res:?}").contains("secret"));
    }

    #[test]
    fn postgrest_requests_name_the_peeper_schema_by_method() {
        let get = ApiRequest::rest_get("devices?select=device_id");
        assert_eq!(get.method, Method::Get);
        assert_eq!(get.path_and_query, "/rest/v1/devices?select=device_id");
        assert_eq!(get.header("Accept-Profile"), Some("peeper"));
        assert_eq!(get.header("Content-Profile"), None);

        let rpc = ApiRequest::rpc("commit", "{}".into()).bearer("t");
        assert_eq!(rpc.method, Method::Post);
        assert_eq!(rpc.path_and_query, "/rest/v1/rpc/commit");
        assert_eq!(rpc.header("Content-Profile"), Some("peeper"));
        assert_eq!(rpc.header("Accept-Profile"), None);
        assert_eq!(DB_SCHEMA, "peeper");
    }

    #[test]
    fn auth_requests_carry_no_profile_header() {
        let auth = ApiRequest::post("/auth/v1/token?grant_type=refresh_token", "{}".into());
        assert_eq!(auth.header("Accept-Profile"), None);
        assert_eq!(auth.header("Content-Profile"), None);
    }
}
