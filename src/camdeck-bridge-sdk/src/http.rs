//! The HTTP client settings the cloud bridges share. TLS is not here: each bridge owns its
//! rustls dependency (ADR-0012), so this crate stays TLS-free.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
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

/// False for an address that is this machine, a private network or another range that is
/// not routable on the public internet: loopback, private, link-local, carrier-grade NAT,
/// unique-local, multicast, unspecified, `0.0.0.0/8`, `192.0.0.0/24`, `198.18.0.0/15`,
/// `240.0.0.0/4`, and the IPv6 forms that carry an IPv4 address: IPv4-mapped
/// `::ffff:0:0/96` and IPv4-compatible `::/96` are judged as the IPv4 address they hold,
/// NAT64 `64:ff9b::/96` and 6to4 `2002::/16` are refused outright.
pub fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => public_v6(v6),
    }
}

/// The addresses a host name resolved to, if there is at least one and every one is public
/// (see [`public_ip`]); `None` otherwise. One private address among public ones refuses the
/// whole set, so a name cannot hide a LAN address behind a public one.
pub fn only_public_ips(ips: Vec<IpAddr>) -> Option<Vec<IpAddr>> {
    (!ips.is_empty() && ips.iter().all(|&ip| public_ip(ip))).then_some(ips)
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        // 0.0.0.0/8, "this network"
        || a == 0
        // 100.64.0.0/10, carrier-grade NAT
        || (a == 100 && (b & 0xC0) == 64)
        // 192.0.0.0/24, IETF protocol assignments
        || (a == 192 && b == 0 && c == 0)
        // 198.18.0.0/15, benchmarking
        || (a == 198 && (b & 0xFE) == 18)
        // 240.0.0.0/4, reserved
        || a >= 240)
}

fn public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return public_v4(v4);
    }
    let s = ip.segments();
    // ::/96 holds an IPv4 address in the last 32 bits (`::a.b.c.d`). `::` and `::1` fall
    // here too and are refused by the IPv4 rules (0.0.0.0/8).
    if s[..6].iter().all(|&x| x == 0) {
        return public_v4(Ipv4Addr::new(
            (s[6] >> 8) as u8,
            s[6] as u8,
            (s[7] >> 8) as u8,
            s[7] as u8,
        ));
    }
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        // fc00::/7 unique local, fe80::/10 link local
        || (s[0] & 0xFE00) == 0xFC00
        || (s[0] & 0xFFC0) == 0xFE80
        // 64:ff9b::/96, NAT64: it reaches any IPv4 host, including private ones
        || (s[0] == 0x64 && s[1] == 0xFF9B && s[2..6].iter().all(|&x| x == 0))
        // 2002::/16, 6to4: it embeds an IPv4 address the same way
        || s[0] == 0x2002)
}

/// False for a host name or address that is this machine or a private network: a non-public
/// IP literal (see [`public_ip`]), `localhost`, `localhost.localdomain`, a name without a
/// dot, and the `.localhost`, `.local`, `.internal`, `.lan` and `.home.arpa` suffixes.
///
/// Precondition: `host` is the host part of a URL already parsed by the `url` crate (for
/// example `reqwest::Url::host_str`). That parse has already stripped any userinfo and
/// port, and has normalised IPv4 forms such as `0x7f.1` or `2130706433` to dotted quads.
/// This function does neither: a raw `user@host` or `host:port` string is not a host.
/// An IPv6 literal may be in brackets.
///
/// A name passing here can still resolve to a private address (`127.0.0.1.nip.io`), so a
/// client that fetches cloud-supplied URLs must also check each resolved address with
/// [`public_ip`]. A picture URL from the cloud must pass this at every hop, so a redirect
/// cannot aim the bridge at the LAN.
pub fn public_host(host: &str) -> bool {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return public_ip(ip);
    }
    let name = host.trim_end_matches('.').to_ascii_lowercase();
    name.contains('.')
        && name != "localhost"
        && name != "localhost.localdomain"
        && !name.ends_with(".localhost")
        && !name.ends_with(".local")
        && !name.ends_with(".internal")
        && !name.ends_with(".lan")
        && !name.ends_with(".home.arpa")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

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
            "localhost.localdomain",
            "LocalHost.LocalDomain.",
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
            "router.lan",
            "nas.home.arpa",
            "NAS.Home.ARPA.",
            "intranet",
        ] {
            assert!(!public_host(bad), "{bad}");
        }
    }

    #[test]
    fn public_hosts_are_accepted() {
        for good in [
            "pic.example.com",
            "8.8.8.8",
            "[2606:4700::1111]",
            // look like a blocked suffix without being one
            "lan.example.com",
            "arpa.example.com",
            "home.arpa.example.com",
        ] {
            assert!(public_host(good), "{good}");
        }
    }

    #[test]
    fn ipv4_ranges_that_are_not_public_internet_are_refused() {
        for bad in [
            "0.0.0.0",
            "0.1.2.3",
            "0.255.255.255",
            "192.0.0.0",
            "192.0.0.170",
            "198.18.0.1",
            "198.19.255.254",
            "240.0.0.1",
            "250.1.2.3",
            "255.255.255.255",
        ] {
            assert!(!public_ip(ip(bad)), "{bad}");
            assert!(!public_host(bad), "{bad}");
        }
    }

    #[test]
    fn neighbours_of_the_refused_ipv4_ranges_stay_public() {
        for good in [
            "1.0.0.1",
            "191.255.255.255",
            "192.0.1.1",
            "192.0.2.1",
            "198.17.255.255",
            "198.20.0.1",
            "223.255.255.254",
            "100.63.255.255",
            "100.128.0.1",
        ] {
            assert!(public_ip(ip(good)), "{good}");
            assert!(public_host(good), "{good}");
        }
    }

    #[test]
    fn ipv4_compatible_ipv6_is_judged_as_the_embedded_ipv4() {
        for bad in [
            "::127.0.0.1",
            "::10.0.0.1",
            "::192.168.1.1",
            "::169.254.169.254",
            "::7f00:1",
            "::a00:1",
        ] {
            assert!(!public_ip(ip(bad)), "{bad}");
            assert!(!public_host(&format!("[{bad}]")), "{bad}");
        }
        // The embedded address is public, so the compatible form is too.
        assert!(public_ip(ip("::8.8.8.8")));
        // IPv4-mapped keeps working both ways.
        assert!(public_ip(ip("::ffff:8.8.8.8")));
        assert!(!public_ip(ip("::ffff:127.0.0.1")));
    }

    #[test]
    fn a_resolved_set_is_public_only_when_every_address_is() {
        let public = vec![ip("8.8.8.8"), ip("2606:4700::1111")];
        assert_eq!(only_public_ips(public.clone()), Some(public));
        assert_eq!(only_public_ips(vec![]), None);
        assert_eq!(only_public_ips(vec![ip("127.0.0.1")]), None);
        assert_eq!(only_public_ips(vec![ip("8.8.8.8"), ip("10.0.0.1")]), None);
        assert_eq!(only_public_ips(vec![ip("::ffff:192.168.0.1")]), None);
    }

    #[test]
    fn nat64_and_6to4_are_refused_whatever_they_embed() {
        for bad in [
            "64:ff9b::7f00:1",
            "64:ff9b::a00:1",
            "64:ff9b::808:808",
            "2002:7f00:1::1",
            "2002:c0a8:101::1",
            "2002:808:808::1",
        ] {
            assert!(!public_ip(ip(bad)), "{bad}");
            assert!(!public_host(&format!("[{bad}]")), "{bad}");
        }
        // 64:ff9b:1::/48 (local-use NAT64) is a different prefix and is left alone.
        assert!(public_ip(ip("64:ff9b:1::1")));
    }
}
