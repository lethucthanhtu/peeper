use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::time::Duration;

use super::HttpStatus;

/// The ports Peeper selects to avoid Windows' commonly reserved high-port range.
pub const FIRST_PORT: u16 = 40000;
const LAST_PORT: u16 = 49151;
const PORT_COUNT: u32 = LAST_PORT as u32 - FIRST_PORT as u32 + 1;

/// A random port in the configured range that nobody listens on right now (best effort), never
/// `not`.
pub fn random_port(not: u16) -> u16 {
    let mut pick = FIRST_PORT;
    for _ in 0..32 {
        let mut bytes = [0u8; 4];
        if getrandom::fill(&mut bytes).is_err() {
            break;
        }
        pick = FIRST_PORT + (u32::from_le_bytes(bytes) % PORT_COUNT) as u16;
        if pick != not && TcpListener::bind((Ipv4Addr::LOCALHOST, pick)).is_ok() {
            return pick;
        }
    }
    pick
}

/// Binds `127.0.0.1:port` exclusively and distinguishes a listener from a Windows reservation.
/// Must run inside the host's runtime.
pub(super) fn bind(port: u16) -> Result<tokio::net::TcpListener, HttpStatus> {
    let listener = match peeper_mcp::bind::bind_exclusive(port) {
        Ok(listener) => listener,
        Err(e) => {
            let status = classify_bind_error(&e, || loopback_listener_is_present(port));
            match status {
                HttpStatus::PortBusy => {
                    tracing::warn!("the MCP HTTP port is in use by another program");
                }
                HttpStatus::PortReserved => {
                    tracing::warn!("Windows reserved the MCP HTTP port; no program is listening");
                }
                _ => {
                    tracing::warn!(kind = ?e.kind(), "the MCP HTTP server could not open its port")
                }
            }
            return Err(status);
        }
    };
    tokio::net::TcpListener::from_std(listener).map_err(|_| HttpStatus::Failed)
}

fn classify_bind_error(e: &io::Error, probe: impl FnOnce() -> bool) -> HttpStatus {
    match e.kind() {
        io::ErrorKind::AddrInUse => HttpStatus::PortBusy,
        io::ErrorKind::PermissionDenied => {
            if probe() {
                HttpStatus::PortBusy
            } else {
                HttpStatus::PortReserved
            }
        }
        _ => HttpStatus::Failed,
    }
}

/// Windows may refuse a bind for either an exclusive listener or a reserved port.
fn loopback_listener_is_present(port: u16) -> bool {
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
    match TcpStream::connect_timeout(&address.into(), Duration::from_millis(200)) {
        Ok(stream) => {
            drop(stream);
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_ports_are_in_the_configured_range_and_differ_from_the_current_one() {
        assert_eq!(FIRST_PORT, 40_000);
        assert_eq!(LAST_PORT, 49_151);
        for _ in 0..20 {
            let port = random_port(FIRST_PORT);
            assert!((40_000..=49_151).contains(&port), "{port}");
            assert_ne!(port, FIRST_PORT);
        }
    }

    #[test]
    fn permission_denied_is_reserved_when_the_probe_finds_no_listener() {
        let status =
            classify_bind_error(&io::Error::from(io::ErrorKind::PermissionDenied), || false);
        assert_eq!(status, HttpStatus::PortReserved);
    }

    #[test]
    fn permission_denied_is_busy_when_the_probe_finds_a_listener() {
        let status =
            classify_bind_error(&io::Error::from(io::ErrorKind::PermissionDenied), || true);
        assert_eq!(status, HttpStatus::PortBusy);
    }

    #[test]
    fn address_in_use_does_not_call_the_probe() {
        let status = classify_bind_error(&io::Error::from(io::ErrorKind::AddrInUse), || {
            panic!("AddrInUse must not probe")
        });
        assert_eq!(status, HttpStatus::PortBusy);
    }

    #[test]
    fn other_bind_errors_are_failed_without_probing() {
        let status =
            classify_bind_error(&io::Error::from(io::ErrorKind::ConnectionRefused), || {
                panic!("other errors must not probe")
            });
        assert_eq!(status, HttpStatus::Failed);
    }

    #[test]
    fn loopback_probe_tracks_an_exclusive_listener() {
        let listener = peeper_mcp::bind::bind_exclusive(0).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(loopback_listener_is_present(port));
        drop(listener);
        assert!(!loopback_listener_is_present(port));
    }
}
