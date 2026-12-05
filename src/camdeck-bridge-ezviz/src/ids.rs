//! The device ids this bridge hands out: `ezviz:` plus the camera serial.

/// Prefix of every device id this bridge hands out.
const ID_PREFIX: &str = "ezviz:";

/// The device id for a camera serial.
pub fn device_id(serial: &str) -> String {
    format!("{ID_PREFIX}{serial}")
}

/// The camera serial inside a device id, or `None` when the id is not ours.
pub fn serial_of(device_id: &str) -> Option<&str> {
    device_id
        .strip_prefix(ID_PREFIX)
        .filter(|serial| !serial.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        assert_eq!(device_id("ABC"), "ezviz:ABC");
        assert_eq!(serial_of("ezviz:ABC"), Some("ABC"));
        assert_eq!(serial_of("ezviz:"), None);
        assert_eq!(serial_of("fake:ABC"), None);
    }
}
