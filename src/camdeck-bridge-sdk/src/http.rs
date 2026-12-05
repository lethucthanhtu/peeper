//! The HTTP client settings the cloud bridges share. TLS is not here: each bridge owns its
//! rustls dependency (ADR-0012), so this crate stays TLS-free.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::Duration;

/// Longest a cloud request may take.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest a connection to the cloud may take to open.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Redirects followed while fetching one alarm picture. The HTTP clients never follow a
/// redirect themselves: each hop is re-checked with [`public_host`] first.
pub const MAX_PICTURE_HOPS: usize = 3;

/// A base URL that replaces the real cloud host (tests, wiremock): trimmed, without a
/// trailing `/`. `None` unless it starts with `http://` or `https://`.
pub fn fixed_base_url(base: &str) -> Option<String> {
    let base = base.trim().trim_end_matches('/');
    (base.starts_with("http://") || base.starts_with("https://")).then(|| base.to_string())
}

/// False for a host name or address that is this machine or a private network: loopback,
/// private, link-local, carrier-grade NAT, unique-local, multicast and unspecified IP
/// literals (an IPv4-mapped IPv6 one counts as its IPv4 address), `localhost`, a name
/// without a dot, and the `.localhost`, `.local` and `.internal` suffixes. `host` is the
/// host part of a parsed URL (an IPv6 literal may be in brackets). A picture URL from the
/// cloud must pass this at every hop, so a redirect cannot aim the bridge at the LAN.
pub fn public_host(host: &str) -> bool {
    fn public_v4(ip: Ipv4Addr) -> bool {
        !(ip.is_loopback()
            || ip.is_private()
            || ip.is_link_local()
            || ip.is_unspecified()
            || ip.is_broadcast()
            || ip.is_multicast()
            // 100.64.0.0/10, carrier-grade NAT
            || (ip.octets()[0] == 100 && (ip.octets()[1] & 0xC0) == 64))
    }
    fn public_v6(ip: Ipv6Addr) -> bool {
        if let Some(v4) = ip.to_ipv4_mapped() {
            return public_v4(v4);
        }
        let first = ip.segments()[0];
        !(ip.is_loopback()
            || ip.is_unspecified()
            || ip.is_multicast()
            // fc00::/7 unique local, fe80::/10 link local
            || (first & 0xFE00) == 0xFC00
            || (first & 0xFFC0) == 0xFE80)
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<Ipv4Addr>() {
        return public_v4(ip);
    }
    if let Ok(ip) = bare.parse::<Ipv6Addr>() {
        return public_v6(ip);
    }
    let name = host.trim_end_matches('.').to_ascii_lowercase();
    name.contains('.')
        && name != "localhost"
        && !name.ends_with(".localhost")
        && !name.ends_with(".local")
        && !name.ends_with(".internal")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_url_is_trimmed_and_must_be_http() {
        assert_eq!(
            fixed_base_url("  http://127.0.0.1:9/ ").as_deref(),
            Some("http://127.0.0.1:9")
        );
        assert_eq!(
            fixed_base_url("https://h.example//").as_deref(),
            Some("https://h.example")
        );
        assert_eq!(fixed_base_url("ftp://h.example"), None);
        assert_eq!(fixed_base_url("h.example"), None);
    }

    #[test]
    fn private_and_local_hosts_are_not_public() {
        for bad in [
            "localhost",
            "LOCALHOST.",
            "a.localhost",
            "127.0.0.1",
            "192.168.1.5",
            "10.0.0.1",
            "172.16.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "[::1]",
            "[::]",
            "[fe80::1]",
            "[fd00::1]",
            "[::ffff:10.0.0.1]",
            "printer.local",
            "svc.internal",
            "intranet",
        ] {
            assert!(!public_host(bad), "{bad}");
        }
    }

    #[test]
    fn public_hosts_are_accepted() {
        for good in ["pic.example.com", "8.8.8.8", "[2606:4700::1111]"] {
            assert!(public_host(good), "{good}");
        }
    }
}
