//! The listening socket of `peeper-mcp --http` (ADR-0047).
//!
//! Windows lets a second program bind a port that already has a listener when it asks for
//! `SO_REUSEADDR`, and then receive some of the connections. `SO_EXCLUSIVEADDRUSE`, set before
//! `bind`, refuses that, so nobody can share or hijack the port while this process holds it.
//! Only `127.0.0.1` is ever bound. This is the only unsafe code besides the pipe owner check.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::os::windows::io::AsRawSocket;

use socket2::{Domain, Protocol, Socket, Type};
use windows::Win32::Networking::WinSock::{SO_EXCLUSIVEADDRUSE, SOCKET, SOCKET_ERROR, SOL_SOCKET};

/// Listens on `127.0.0.1:port` and nowhere else, refusing to share the port with anyone.
pub fn bind_exclusive(port: u16) -> io::Result<TcpListener> {
    let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))?;
    set_exclusive(&socket)?;
    socket.bind(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)).into())?;
    socket.listen(64)?;
    socket.set_nonblocking(true)?;
    Ok(socket.into())
}

fn set_exclusive(socket: &Socket) -> io::Result<()> {
    let on = 1i32.to_ne_bytes();
    // SAFETY: the handle is a live socket owned by `socket` for the whole call, and `on` is a
    // 4-byte int, the size `SO_EXCLUSIVEADDRUSE` expects.
    let result = unsafe {
        windows::Win32::Networking::WinSock::setsockopt(
            SOCKET(socket.as_raw_socket() as usize),
            SOL_SOCKET,
            SO_EXCLUSIVEADDRUSE,
            Some(&on),
        )
    };
    if result == SOCKET_ERROR {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_exclusive_bind_of_the_same_port_fails() {
        let first = bind_exclusive(0).unwrap();
        let port = first.local_addr().unwrap().port();
        assert!(first.local_addr().unwrap().ip().is_loopback());
        assert!(bind_exclusive(port).is_err(), "port {port} was shared");
    }

    #[test]
    fn a_program_asking_to_share_the_port_is_refused() {
        let first = bind_exclusive(0).unwrap();
        let port = first.local_addr().unwrap().port();
        let other = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP)).unwrap();
        other.set_reuse_address(true).unwrap();
        let addr: SocketAddr = (Ipv4Addr::LOCALHOST, port).into();
        assert!(
            other.bind(&addr.into()).is_err(),
            "port {port} was hijacked"
        );
    }
}
