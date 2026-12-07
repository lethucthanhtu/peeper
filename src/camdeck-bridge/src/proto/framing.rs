//! Content-Length framing for camdeck-bridge/1 (bp §3).
//!
//! Each message is `Content-Length: <n>\r\n` (other headers ignored), `\r\n`, then `n`
//! bytes of UTF-8 JSON.

use std::io;

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Largest accepted frame body: 4 MiB.
pub const MAX_FRAME: usize = 4 * 1024 * 1024;

/// Longest accepted header line, CRLF included.
const MAX_HEADER_LINE: usize = 1024;

/// Most header lines accepted in one frame, the blank line excluded.
const MAX_HEADER_LINES: usize = 32;

/// A framing failure. Every variant except a clean EOF ends the connection.
#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    /// Read failure, including EOF inside a header or body (`UnexpectedEof`).
    #[error("frame i/o: {0}")]
    Io(#[from] io::Error),
    /// The header block had no `Content-Length`.
    #[error("frame has no Content-Length header")]
    MissingLength,
    /// `Content-Length` is above [`MAX_FRAME`].
    #[error("frame of {0} bytes exceeds the {MAX_FRAME}-byte limit")]
    TooLarge(usize),
    /// A header line is malformed or too long.
    #[error("bad frame header: {0}")]
    BadHeader(String),
}

/// Reads one header line without its CRLF. `Ok(None)` means EOF before any byte.
async fn read_header_line<R: AsyncBufRead + Unpin>(
    r: &mut R,
) -> Result<Option<Vec<u8>>, FrameError> {
    let mut line = Vec::new();
    loop {
        let buf = r.fill_buf().await?;
        if buf.is_empty() {
            if line.is_empty() {
                return Ok(None);
            }
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
        }
        let (take, done) = match buf.iter().position(|&b| b == b'\n') {
            Some(i) => (i + 1, true),
            None => (buf.len(), false),
        };
        line.extend_from_slice(&buf[..take]);
        r.consume(take);
        if line.len() > MAX_HEADER_LINE {
            return Err(FrameError::BadHeader("header line too long".into()));
        }
        if done {
            if line.ends_with(b"\r\n") {
                line.truncate(line.len() - 2);
                return Ok(Some(line));
            }
            return Err(FrameError::BadHeader(
                "header line not ended by CRLF".into(),
            ));
        }
    }
}

/// Reads one frame body. Returns `None` only on a clean EOF before the first header byte.
/// A `Content-Length` above [`MAX_FRAME`] is rejected before the body is read.
pub async fn read_frame<R: AsyncBufRead + Unpin>(r: &mut R) -> Result<Option<Vec<u8>>, FrameError> {
    let mut length: Option<usize> = None;
    let mut first = true;
    let mut lines = 0usize;
    loop {
        let line = match read_header_line(r).await? {
            Some(line) => line,
            None if first => return Ok(None),
            None => return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()),
        };
        first = false;
        if line.is_empty() {
            break;
        }
        lines += 1;
        if lines > MAX_HEADER_LINES {
            return Err(FrameError::BadHeader("too many header lines".into()));
        }
        let text = std::str::from_utf8(&line)
            .map_err(|_| FrameError::BadHeader("header is not UTF-8".into()))?;
        let (name, value) = text
            .split_once(':')
            .ok_or_else(|| FrameError::BadHeader(format!("no colon in {text:?}")))?;
        if name.trim().eq_ignore_ascii_case("content-length") {
            let n: usize = value
                .trim()
                .parse()
                .map_err(|_| FrameError::BadHeader(format!("bad Content-Length {value:?}")))?;
            if n > MAX_FRAME {
                return Err(FrameError::TooLarge(n));
            }
            // Two lengths are a smuggling vector: refuse rather than pick one.
            if length.replace(n).is_some() {
                return Err(FrameError::BadHeader("duplicate Content-Length".into()));
            }
        }
    }
    let n = length.ok_or(FrameError::MissingLength)?;
    let mut body = vec![0; n];
    r.read_exact(&mut body).await?;
    Ok(Some(body))
}

/// Writes one frame (header and body in one write) and flushes.
pub async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, body: &[u8]) -> io::Result<()> {
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    w.write_all(&out).await?;
    w.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::BufReader;

    #[tokio::test]
    async fn framing_roundtrip_and_split_reads() {
        let mut buf = Vec::new();
        write_frame(&mut buf, br#"{"jsonrpc":"2.0","method":"x"}"#)
            .await
            .unwrap();
        let mut r = tokio_test::io::Builder::new()
            .read(&buf[..7])
            .read(&buf[7..])
            .build();
        assert_eq!(
            read_frame(&mut BufReader::new(&mut r))
                .await
                .unwrap()
                .unwrap(),
            br#"{"jsonrpc":"2.0","method":"x"}"#
        );
    }

    #[tokio::test]
    async fn framing_rejects_oversize_before_reading_body() {
        let hdr = format!("Content-Length: {}\r\n\r\n", MAX_FRAME + 1);
        assert!(matches!(
            read_frame(&mut BufReader::new(hdr.as_bytes())).await,
            Err(FrameError::TooLarge(_))
        ));
    }

    #[tokio::test]
    async fn framing_eof_is_none() {
        assert!(
            read_frame(&mut BufReader::new(&b""[..]))
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn framing_truncated_body_is_io_error() {
        let r = read_frame(&mut BufReader::new(&b"Content-Length: 100\r\n\r\nabc"[..])).await;
        assert!(matches!(r, Err(FrameError::Io(_))));
    }

    #[tokio::test]
    async fn framing_headers_are_case_insensitive_and_extra_ignored() {
        let raw = b"content-length: 2\r\nContent-Type: x\r\n\r\n{}";
        let body = read_frame(&mut BufReader::new(&raw[..]))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(body, b"{}");
        let r = read_frame(&mut BufReader::new(&b"X: 1\r\n\r\n"[..])).await;
        assert!(matches!(r, Err(FrameError::MissingLength)));
        let r = read_frame(&mut BufReader::new(&b"Content-Length: 2\n\n{}"[..])).await;
        assert!(matches!(r, Err(FrameError::BadHeader(_))));
    }

    #[tokio::test]
    async fn framing_rejects_duplicate_content_length() {
        for raw in [
            &b"Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}"[..],
            &b"Content-Length: 2\r\ncontent-length: 9\r\n\r\n{}"[..],
        ] {
            let r = read_frame(&mut BufReader::new(raw)).await;
            assert!(matches!(r, Err(FrameError::BadHeader(_))), "{r:?}");
        }
    }

    #[tokio::test]
    async fn framing_caps_header_lines_per_frame() {
        let frame = |extra: usize| {
            let mut s = String::from("Content-Length: 2\r\n");
            for i in 0..extra {
                s.push_str(&format!("X-{i}: v\r\n"));
            }
            s.push_str("\r\n{}");
            s
        };
        let ok = frame(MAX_HEADER_LINES - 1);
        let body = read_frame(&mut BufReader::new(ok.as_bytes()))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(body, b"{}");

        let many = frame(MAX_HEADER_LINES);
        let r = read_frame(&mut BufReader::new(many.as_bytes())).await;
        assert!(matches!(r, Err(FrameError::BadHeader(_))), "{r:?}");
    }
}
