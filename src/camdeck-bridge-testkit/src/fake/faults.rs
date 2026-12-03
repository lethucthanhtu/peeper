//! Owner: T8. Fault injection and diagnostic switches for the fake bridge.
//!
//! Every switch the later host and supervisor tests need lives here, so those tasks never
//! edit the testkit (plan T8).

use std::ffi::OsString;
use std::io::{self, Write};
use std::time::Duration;

/// How long `--slow-ping` delays every `$/ping` reply.
pub const SLOW_PING_DELAY: Duration = Duration::from_secs(25);

/// How many bytes `--stderr-flood` writes to stderr at startup.
pub const STDERR_FLOOD_BYTES: usize = 10 * 1024 * 1024;

/// What garbage `--stdout-garbage` writes to stdout before the first response.
pub const STDOUT_GARBAGE: &[u8] = b"garbage\r\n\r\n";

/// Exit code used by `--crash-on-eof` instead of 0 on stdin EOF.
pub const CRASH_ON_EOF_EXIT_CODE: i32 = 101;

/// Command-line switches of `camdeck-bridge-fake` that change its behaviour.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Faults {
    /// `--fake`: the bridge runs in fake mode and sends `$/fake.*` notifications
    /// (bp §13 Check 9). Without it, `$/fake.*` is neither sent nor handled.
    pub fake: bool,
    /// `--crash-after N`: the process exits with code 3 after N inbound messages.
    pub crash_after: Option<u64>,
    /// `--hang`: stop reading and replying after `initialize`.
    pub hang: bool,
    /// `--stdout-garbage`: write [`STDOUT_GARBAGE`] before the first response.
    pub stdout_garbage: bool,
    /// `--leak-secret`: print the token received by `account.connect` to stderr.
    pub leak_secret: bool,
    /// `--slow-ping`: delay every `$/ping` reply by [`SLOW_PING_DELAY`].
    pub slow_ping: bool,
    /// `--reply-to-notifications`: answer every unknown notification with a
    /// -32601 error carrying `id: null` (violates bp §3).
    pub reply_to_notifications: bool,
    /// `--crash-on-eof`: exit with [`CRASH_ON_EOF_EXIT_CODE`] instead of 0 when stdin is closed.
    pub crash_on_eof: bool,
    /// `--stream-pipe`: answer `stream.open` with `kind: "pipe"` when the host offers a
    /// `pipeName` (bp 7.3). The bogus `url` proves the host uses its own pipe name.
    pub stream_pipe: bool,
    /// `--connect-delay-ms N`: `account.connect` replies at once with a `CONNECTING`
    /// state, like the real EZVIZ and Imou bridges, and reports `CONNECTED` only after
    /// N ms. Until then `devices.list` returns no devices for the account.
    pub connect_delay: Option<Duration>,
}

/// Writes the sorted variable *names* (never values), one per line, prefixed `ENV `.
pub fn write_env_names<W: Write>(
    w: &mut W,
    names: impl IntoIterator<Item = OsString>,
) -> io::Result<()> {
    let mut names: Vec<String> = names
        .into_iter()
        .map(|n| n.to_string_lossy().into_owned())
        .collect();
    names.sort();
    for name in names {
        writeln!(w, "ENV {name}")?;
    }
    w.flush()
}

/// Writes [`STDERR_FLOOD_BYTES`] bytes of `x` lines (each 1 KiB including the newline).
pub fn write_stderr_flood<W: Write>(w: &mut W) -> io::Result<()> {
    let mut line = vec![b'x'; 1023];
    line.push(b'\n');
    for _ in 0..STDERR_FLOOD_BYTES / line.len() {
        w.write_all(&line)?;
    }
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_names_are_sorted_and_have_no_values() {
        let mut out = Vec::new();
        write_env_names(
            &mut out,
            ["PATH".into(), "CAMDECK_HOME".into(), "SystemRoot".into()],
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "ENV CAMDECK_HOME\nENV PATH\nENV SystemRoot\n"
        );
    }

    #[test]
    fn stderr_flood_is_ten_mib_of_x_lines() {
        let mut out = Vec::new();
        write_stderr_flood(&mut out).unwrap();
        assert_eq!(out.len(), STDERR_FLOOD_BYTES);
        assert!(out.iter().all(|&b| b == b'x' || b == b'\n'));
    }
}
