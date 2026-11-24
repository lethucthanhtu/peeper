//! Owner: T4. Tolerant INI parser for EZVIZ Studio files.
//!
//! Studio writes its INI files either as UTF-16LE with a BOM (Win32
//! `WritePrivateProfileStringW`) or as ANSI/UTF-8 text. Section and key names compare
//! ASCII-case-insensitively, `;` and `#` start comment lines, and lines without `=` are
//! ignored. `Ini` deliberately has no `Debug` impl: Studio INI files can hold account
//! values that must never reach a log.

use super::ImportError;

/// Decodes a Studio text file. A UTF-8, UTF-16LE or UTF-16BE BOM selects the encoding;
/// without a BOM, valid UTF-8 is used as-is and anything else is read as Latin-1 (ANSI),
/// which keeps ASCII serials and keys intact.
pub fn decode_text(bytes: &[u8]) -> Result<String, ImportError> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8(rest.to_vec()).map_err(|_| ImportError::Encoding);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16(rest, u16::from_be_bytes);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(text.to_owned()),
        Err(_) => Ok(bytes.iter().map(|&b| char::from(b)).collect()),
    }
}

fn decode_utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Result<String, ImportError> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return Err(ImportError::Encoding);
    }
    let units = pairs.iter().map(|pair| unit(*pair));
    char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .map_err(|_| ImportError::Encoding)
}

struct Section {
    name: String,
    entries: Vec<(String, String)>,
}

/// A parsed INI file. Entries before the first section header belong to section `""`.
pub struct Ini {
    sections: Vec<Section>,
}

impl Ini {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ImportError> {
        Ok(Self::parse(&decode_text(bytes)?))
    }

    pub fn parse(text: &str) -> Self {
        let mut sections = vec![Section {
            name: String::new(),
            entries: Vec::new(),
        }];
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                sections.push(Section {
                    name: name.trim().to_owned(),
                    entries: Vec::new(),
                });
            } else if let Some((key, value)) = line.split_once('=')
                && let Some(current) = sections.last_mut()
            {
                // `sections` starts with the unnamed section, so there is always a last one.
                current
                    .entries
                    .push((key.trim().to_owned(), unquote(value.trim()).to_owned()));
            }
        }
        Self { sections }
    }

    /// The first value of `key` in `section`.
    pub fn get<'a>(&'a self, section: &str, key: &str) -> Option<&'a str> {
        self.section(section)
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    }

    /// Every entry of every section named `name`, in file order.
    pub fn section<'a>(&'a self, name: &str) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.sections
            .iter()
            .filter(move |s| s.name.eq_ignore_ascii_case(name))
            .flat_map(|s| s.entries.iter().map(|(k, v)| (k.as_str(), v.as_str())))
    }

    /// Every entry in the file as `(section, key, value)`, in file order.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        self.sections.iter().flat_map(|s| {
            s.entries
                .iter()
                .map(move |(k, v)| (s.name.as_str(), k.as_str(), v.as_str()))
        })
    }
}

fn unquote(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16le_with_bom(text: &str) -> Vec<u8> {
        let mut out = vec![0xFF, 0xFE];
        out.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        out
    }

    #[test]
    fn decodes_utf16le_bom_utf8_and_ansi() {
        assert_eq!(decode_text(&utf16le_with_bom("Cổng")).unwrap(), "Cổng");
        assert_eq!(decode_text("Cổng".as_bytes()).unwrap(), "Cổng");
        assert_eq!(decode_text(b"\xEF\xBB\xBFabc").unwrap(), "abc");
        assert_eq!(decode_text(b"\xFE\xFF\x00a").unwrap(), "a");
        assert_eq!(decode_text(b"caf\xE9").unwrap(), "café");
    }

    #[test]
    fn broken_utf16_is_an_encoding_error() {
        assert_eq!(decode_text(b"\xFF\xFEa"), Err(ImportError::Encoding));
        assert_eq!(decode_text(b"\xFF\xFE\x00\xD8"), Err(ImportError::Encoding));
    }

    #[test]
    fn sections_keys_comments_and_case() {
        let ini = Ini::parse(
            "top=1\r\n; comment\r\n# other\r\n[Path]\r\n PhotoPath = \"E:\\P\" \r\nnoequals\r\n[path]\r\nX=y=z\r\n",
        );
        assert_eq!(ini.get("", "TOP"), Some("1"));
        assert_eq!(ini.get("PATH", "photopath"), Some("E:\\P"));
        assert_eq!(ini.get("Path", "x"), Some("y=z"));
        assert_eq!(ini.get("Path", "noequals"), None);
        assert_eq!(ini.section("path").count(), 2);
        assert_eq!(ini.entries().count(), 3);
    }
}
