//! DNS for alarm-picture downloads. A picture URL comes from the cloud, so a host name that
//! passes the lexical `public_host` check can still resolve to this machine or the LAN
//! (`127.0.0.1.nip.io`, a rebinding name). This resolver looks the name up and refuses the
//! whole answer unless every address is public. IP-literal URLs never reach a resolver,
//! so those are covered by the lexical check alone.

use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;

use camdeck_bridge_sdk::http::only_public_ips;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};

type Lookup = Arc<
    dyn Fn(String) -> Pin<Box<dyn Future<Output = io::Result<Vec<IpAddr>>> + Send>> + Send + Sync,
>;

/// The resolver's refusal of a non-public answer. The fetch code recognises it (see
/// [`is_refusal`]) and reports the same error as an unusable picture URL, not a network
/// failure: retrying cannot help, and a network error might make the host retry.
#[derive(Debug)]
struct NonPublicAnswer;

impl std::fmt::Display for NonPublicAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("host resolves to a non-public address")
    }
}

impl std::error::Error for NonPublicAnswer {}

/// Whether `e`, or something in its source chain, is the resolver refusing a non-public
/// answer (reqwest wraps the resolver's error a few layers deep).
pub(super) fn is_refusal(e: &(dyn std::error::Error + 'static)) -> bool {
    let mut cur = Some(e);
    while let Some(err) = cur {
        if err.is::<NonPublicAnswer>() {
            return true;
        }
        // `io::Error::source` skips the error it wraps, so look inside it.
        if let Some(io) = err.downcast_ref::<io::Error>()
            && io
                .get_ref()
                .is_some_and(|inner| inner.is::<NonPublicAnswer>())
        {
            return true;
        }
        cur = err.source();
    }
    false
}

/// A reqwest DNS resolver that answers only with public addresses.
pub(super) struct PublicOnlyDns {
    lookup: Lookup,
}

impl PublicOnlyDns {
    /// Looks names up with the operating system's resolver.
    pub(super) fn system() -> Self {
        Self::with_lookup(|name| async move {
            let addrs = tokio::net::lookup_host((name.as_str(), 0)).await?;
            Ok(addrs.map(|a| a.ip()).collect())
        })
    }

    /// Looks names up with `lookup` (tests use a fake: no real DNS).
    pub(super) fn with_lookup<F, Fut>(lookup: F) -> Self
    where
        F: Fn(String) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = io::Result<Vec<IpAddr>>> + Send + 'static,
    {
        Self {
            lookup: Arc::new(move |name| Box::pin(lookup(name))),
        }
    }
}

impl Resolve for PublicOnlyDns {
    fn resolve(&self, name: Name) -> Resolving {
        let lookup = Arc::clone(&self.lookup);
        Box::pin(async move {
            let ips = lookup(name.as_str().to_string()).await?;
            // Fixed text: it ends up in an error that is logged, and a name from the cloud
            // may carry a signed token.
            let ips = only_public_ips(ips).ok_or_else(|| io::Error::other(NonPublicAnswer))?;
            // Port 0: reqwest puts the URL's port in.
            let addrs: Addrs = Box::new(ips.into_iter().map(|ip| SocketAddr::new(ip, 0)));
            Ok(addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test code")]
    use super::*;

    fn fake(ips: &[&str]) -> PublicOnlyDns {
        let ips: Vec<IpAddr> = ips.iter().map(|s| s.parse().unwrap()).collect();
        PublicOnlyDns::with_lookup(move |_| {
            let ips = ips.clone();
            async move { Ok(ips) }
        })
    }

    async fn resolve(dns: &PublicOnlyDns) -> Result<Vec<IpAddr>, String> {
        let name: Name = "pic.example.com".parse().unwrap();
        match dns.resolve(name).await {
            Ok(addrs) => Ok(addrs.map(|a| a.ip()).collect()),
            Err(e) => Err(e.to_string()),
        }
    }

    #[tokio::test]
    async fn a_name_that_resolves_to_public_addresses_is_allowed() {
        let got = resolve(&fake(&["8.8.8.8", "2606:4700::1111"]))
            .await
            .unwrap();
        assert_eq!(got.len(), 2);
    }

    #[tokio::test]
    async fn a_name_that_resolves_to_a_private_address_is_refused() {
        for ips in [
            &["127.0.0.1"][..],
            &["10.1.2.3"],
            &["169.254.169.254"],
            &["::1"],
            &["::ffff:192.168.0.1"],
            // one private address among public ones refuses the whole answer
            &["8.8.8.8", "192.168.0.10"],
            &[],
        ] {
            let err = resolve(&fake(ips)).await.unwrap_err();
            assert_eq!(err, "host resolves to a non-public address", "{ips:?}");
        }
    }

    #[tokio::test]
    async fn a_failed_lookup_stays_a_failure() {
        let dns = PublicOnlyDns::with_lookup(|_| async { Err(io::Error::other("no such host")) });
        assert!(resolve(&dns).await.is_err());
    }

    #[tokio::test]
    async fn a_client_with_this_resolver_never_connects_to_a_private_answer() {
        // The name resolves to the loopback address where a server is listening: the request
        // must fail at the resolver, so the server sees no connection.
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = server.local_addr().unwrap().port();
        let dns = PublicOnlyDns::with_lookup(|_| async { Ok(vec!["127.0.0.1".parse().unwrap()]) });
        crate::api::install_crypto_provider();
        let client = reqwest::Client::builder()
            .tls_backend_rustls()
            .dns_resolver(dns)
            .build()
            .unwrap();
        let err = client
            .get(format!("http://rebind.example.com:{port}/p.jpg"))
            .send()
            .await
            .unwrap_err();
        assert!(err.is_connect(), "{err}");
        let accepted =
            tokio::time::timeout(std::time::Duration::from_millis(200), server.accept()).await;
        assert!(accepted.is_err(), "the server was reached");
    }
}
