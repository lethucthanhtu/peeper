//! Owner: T4. EZVIZ Studio user config parser.
//!
//! Reads `/UserData/Device` from `UserConfig.xml` (recon studio §4:
//! `Device@Key,Name,PermanentKey`). Only the display name and the serial are kept. The
//! serial may be an attribute or a child element (`Serial`, `SerialNo`, `DevSerial`,
//! `DeviceSerial`). `Key` and `PermanentKey` are skipped without ever being decoded, and
//! XML errors carry only a byte position, never document text.

use quick_xml::XmlVersion;
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

use super::ini::decode_text;
use super::{ImportError, ImportedCamera};

const SERIAL_NAMES: [&str; 4] = ["Serial", "SerialNo", "DevSerial", "DeviceSerial"];

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Name,
    Serial,
}

fn field_of(name: &str) -> Option<Field> {
    if name.eq_ignore_ascii_case("Name") {
        Some(Field::Name)
    } else if SERIAL_NAMES.iter().any(|s| s.eq_ignore_ascii_case(name)) {
        Some(Field::Serial)
    } else {
        None
    }
}

fn is(local_name: &str, expected: &str) -> bool {
    local_name.eq_ignore_ascii_case(expected)
}

#[derive(Default)]
struct DeviceDraft {
    name: Option<String>,
    serial: Option<String>,
}

impl DeviceDraft {
    fn set(&mut self, field: Field, value: String) {
        let value = value.trim().to_owned();
        let slot = match field {
            Field::Name => &mut self.name,
            Field::Serial => &mut self.serial,
        };
        if slot.is_none() && !value.is_empty() {
            *slot = Some(value);
        }
    }

    fn from_attributes(start: &BytesStart<'_>, pos: u64) -> Result<Self, ImportError> {
        let mut draft = Self::default();
        for attr in start.attributes() {
            let attr = attr.map_err(|_| xml_error(pos))?;
            // Decode only the wanted attributes; Key / PermanentKey stay undecoded bytes.
            if let Some(field) = field_of(attr.key.local_name().as_ref()) {
                let value = attr
                    .normalized_value(XmlVersion::Implicit1_0)
                    .map_err(|_| xml_error(pos))?;
                draft.set(field, value.into_owned());
            }
        }
        Ok(draft)
    }

    fn finish(self, out: &mut Vec<ImportedCamera>) {
        let Some(serial) = self.serial else { return };
        if out.iter().any(|c| c.serial.eq_ignore_ascii_case(&serial)) {
            return;
        }
        let name = self.name.unwrap_or_else(|| serial.clone());
        out.push(ImportedCamera { name, serial });
    }
}

fn xml_error(pos: u64) -> ImportError {
    ImportError::Xml(format!("malformed XML near byte {pos}"))
}

pub fn parse_user_config(xml: &[u8]) -> Result<Vec<ImportedCamera>, ImportError> {
    let text = decode_text(xml)?;
    let mut reader = Reader::from_str(&text);
    // No reader-level trimming: it would eat the spaces around entity references.
    // Captured values are trimmed whole in `DeviceDraft::set`.

    let mut cameras = Vec::new();
    // Element nesting depth, and the depth at which the current <Device> was opened.
    let mut depth = 0usize;
    let mut root_is_user_data = false;
    let mut device: Option<(usize, DeviceDraft)> = None;
    // A wanted child of the current device: (its depth, field, text so far).
    let mut capture: Option<(usize, Field, String)> = None;

    loop {
        let pos = reader.buffer_position();
        let event = reader.read_event().map_err(|_| xml_error(pos))?;
        match event {
            Event::Start(start) => {
                depth += 1;
                let local = start.local_name();
                if depth == 1 {
                    root_is_user_data = is(local.as_ref(), "UserData");
                } else if depth == 2 && root_is_user_data && is(local.as_ref(), "Device") {
                    device = Some((depth, DeviceDraft::from_attributes(&start, pos)?));
                } else if let Some((device_depth, _)) = &device
                    && depth == device_depth + 1
                    && let Some(field) = field_of(local.as_ref())
                {
                    capture = Some((depth, field, String::new()));
                }
            }
            Event::Empty(start) => {
                if depth == 1 && root_is_user_data && is(start.local_name().as_ref(), "Device") {
                    DeviceDraft::from_attributes(&start, pos)?.finish(&mut cameras);
                }
            }
            Event::Text(text) => {
                if let Some((d, _, buf)) = &mut capture
                    && *d == depth
                {
                    buf.push_str(&text.xml_content(XmlVersion::Implicit1_0));
                }
            }
            Event::CData(cdata) => {
                if let Some((d, _, buf)) = &mut capture
                    && *d == depth
                {
                    buf.push_str(&cdata.xml_content(XmlVersion::Implicit1_0));
                }
            }
            Event::GeneralRef(reference) => {
                if let Some((d, _, buf)) = &mut capture
                    && *d == depth
                {
                    if let Some(ch) = reference.resolve_char_ref().map_err(|_| xml_error(pos))? {
                        buf.push(ch);
                    } else if let Some(s) = resolve_predefined_entity(&reference) {
                        buf.push_str(s);
                    } else {
                        return Err(xml_error(pos));
                    }
                }
            }
            Event::End(_) => {
                if let Some((d, field, value)) = capture.take_if(|(d, _, _)| *d == depth) {
                    debug_assert_eq!(d, depth);
                    if let Some((_, draft)) = &mut device {
                        draft.set(field, value);
                    }
                }
                if let Some((_, draft)) = device.take_if(|(d, _)| *d == depth) {
                    draft.finish(&mut cameras);
                }
                depth = depth.saturating_sub(1);
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(cameras)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SENTINEL: &str = "SENTINEL-7f3a9c-DO-NOT-LEAK";

    #[test]
    fn user_config_yields_names_and_serials_never_keys() {
        let cams = parse_user_config(include_bytes!(
            "../../../../tests/fixtures/studio/UserConfig.xml"
        ))
        .unwrap();
        assert_eq!(
            cams[0],
            ImportedCamera {
                name: "Cổng trước".into(),
                serial: "FAKESN0001".into()
            }
        );
        assert!(!format!("{cams:?}").contains("SENTINEL"));
    }

    #[test]
    fn serial_as_element_and_entities() {
        let cams = parse_user_config(include_bytes!(
            "../../../../tests/fixtures/studio/UserConfig.xml"
        ))
        .unwrap();
        assert_eq!(
            cams,
            vec![
                ImportedCamera {
                    name: "Cổng trước".into(),
                    serial: "FAKESN0001".into()
                },
                ImportedCamera {
                    name: "Sân sau & cổng".into(),
                    serial: "FAKESN0002".into()
                },
            ]
        );
    }

    #[test]
    fn utf16_document_and_missing_name() {
        let xml = r#"<?xml version="1.0" encoding="UTF-16"?><UserData><Device SerialNO="FAKESN0007" Key="k"/><Device Serial="fakesn0007" Name="dup"/></UserData>"#;
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
        let cams = parse_user_config(&bytes).unwrap();
        assert_eq!(
            cams,
            vec![ImportedCamera {
                name: "FAKESN0007".into(),
                serial: "FAKESN0007".into()
            }]
        );
    }

    #[test]
    fn malformed_xml_error_never_echoes_content() {
        let xml =
            format!(r#"<UserData><Device Key="{SENTINEL}" Serial="S1"><Name>{SENTINEL}</Device>"#);
        let err = parse_user_config(xml.as_bytes()).unwrap_err();
        assert!(matches!(err, ImportError::Xml(_)));
        assert!(!format!("{err:?} {err}").contains("SENTINEL"));
    }

    #[test]
    fn other_roots_are_ignored() {
        let cams =
            parse_user_config(br#"<Users><Device Serial="FAKESN0001" Name="x"/></Users>"#).unwrap();
        assert!(cams.is_empty());
    }
}
