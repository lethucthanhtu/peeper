//! Small encoders for the wire: percent-encoding for URLs and PostgREST's `bytea` text form.

/// Percent-encodes everything except RFC 3986 unreserved characters.
pub fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Decodes `%XX` escapes and `+` (a space in a query). `None` for a bad escape or non-UTF-8.
pub fn pct_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                // Exactly two hex digits: `from_str_radix` alone would take a sign (`%+5`).
                let hex = bytes.get(i + 1..i + 3)?;
                if !hex.iter().all(u8::is_ascii_hexdigit) {
                    return None;
                }
                let hex = std::str::from_utf8(hex).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// The `name=value` pairs of a query string, decoded, in order. `None` if any part is malformed.
pub fn parse_query(query: &str) -> Option<Vec<(String, String)>> {
    query
        .split('&')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (name, value) = part.split_once('=').unwrap_or((part, ""));
            Some((pct_decode(name)?, pct_decode(value)?))
        })
        .collect()
}

/// The only value of `name` in `pairs`: `None` when it is missing or given more than once.
pub fn single<'a>(pairs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let mut found = pairs.iter().filter(|(n, _)| n == name);
    let first = found.next()?;
    if found.next().is_some() {
        return None;
    }
    Some(&first.1)
}

/// PostgREST's text form of `bytea`: a backslash, `x`, then lower case hex.
pub fn bytea(bytes: &[u8]) -> String {
    format!("\\x{}", hex::encode(bytes))
}

/// Parses [`bytea`].
pub fn from_bytea(text: &str) -> Option<Vec<u8>> {
    let hex = text.strip_prefix("\\x")?;
    if hex.bytes().any(|b| b.is_ascii_uppercase()) {
        return hex::decode(hex.to_ascii_lowercase()).ok();
    }
    hex::decode(hex).ok()
}

/// Parses [`bytea`] of exactly `N` bytes.
pub fn from_bytea_n<const N: usize>(text: &str) -> Option<[u8; N]> {
    from_bytea(text)?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encoding_round_trips_and_keeps_unreserved_characters() {
        let raw = "http://127.0.0.1:5/auth/callback?state=a b&x=ü";
        let enc = pct_encode(raw);
        assert!(!enc.contains([':', '/', '?', '&', '=', ' ']));
        assert_eq!(pct_decode(&enc).as_deref(), Some(raw));
        assert_eq!(pct_encode("aZ09-._~"), "aZ09-._~");
        assert_eq!(pct_decode("a+b%2"), None);
        assert_eq!(pct_decode("%ff"), None);
        assert_eq!(pct_decode("%2f%2F").as_deref(), Some("//"));
        for bad in ["%+5", "%-5", "%5", "%", "%g0", "% 5"] {
            assert_eq!(pct_decode(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_query_parameter_given_twice_has_no_single_value() {
        let q = parse_query("state=a&code=x%20y&state=b").unwrap();
        assert_eq!(single(&q, "code"), Some("x y"));
        assert_eq!(single(&q, "state"), None);
        assert_eq!(single(&q, "missing"), None);
    }

    #[test]
    fn bytea_uses_postgrest_hex_text() {
        assert_eq!(bytea(&[0x0a, 0xff]), "\\x0aff");
        assert_eq!(from_bytea("\\x0aFF"), Some(vec![0x0a, 0xff]));
        assert_eq!(from_bytea("0aff"), None);
        assert_eq!(from_bytea("\\x0g"), None);
        assert_eq!(from_bytea_n::<2>("\\x0aff"), Some([0x0a, 0xff]));
        assert_eq!(from_bytea_n::<3>("\\x0aff"), None);
    }
}
