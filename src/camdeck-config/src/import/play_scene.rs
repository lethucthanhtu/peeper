//! Owner: T4. EZVIZ Studio play scene (layout) parser.
//!
//! `config/PlayScene_<user>.ini` holds `LayoutCount` and one `Window<N>=<serial>` entry
//! per occupied window (recon studio §4). Any section is accepted; `Wnd<N>` is accepted as
//! an alias. Empty windows, windows outside the layout and repeated windows are dropped.

use super::ImportedLayout;
use super::ini::Ini;

pub fn parse_play_scene(ini: &[u8]) -> Option<ImportedLayout> {
    let ini = Ini::from_bytes(ini).ok()?;
    let mut layout_count = None;
    let mut slots = Vec::new();
    for (_, key, value) in ini.entries() {
        if key.eq_ignore_ascii_case("LayoutCount") {
            if layout_count.is_none() {
                layout_count = value.parse::<u8>().ok().filter(|n| *n > 0);
            }
        } else if let Some(window) = window_index(key)
            && !value.is_empty()
        {
            slots.push((window, value.to_owned()));
        }
    }
    let layout_count = layout_count?;
    slots.retain(|(window, _)| *window < layout_count);
    slots.sort_by_key(|(window, _)| *window);
    slots.dedup_by_key(|(window, _)| *window);
    Some(ImportedLayout {
        layout_count,
        slots,
    })
}

fn window_index(key: &str) -> Option<u8> {
    ["Window", "Wnd"].iter().find_map(|prefix| {
        let head = key.get(..prefix.len())?;
        if head.eq_ignore_ascii_case(prefix) {
            key[prefix.len()..].parse().ok()
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_scene_layout() {
        let l = parse_play_scene(include_bytes!(
            "../../../../tests/fixtures/studio/PlayScene_fakeuser.ini"
        ))
        .unwrap();
        assert_eq!(l.layout_count, 4);
        assert_eq!(l.slots[0], (0, "FAKESN0001".into()));
        assert_eq!(
            l.slots,
            vec![(0, "FAKESN0001".into()), (1, "FAKESN0002".into())]
        );
    }

    #[test]
    fn no_layout_count_is_none() {
        assert_eq!(
            parse_play_scene(b"[PlayScene]\r\nWindow0=FAKESN0001\r\n"),
            None
        );
        assert_eq!(parse_play_scene(b"LayoutCount=0\r\n"), None);
        assert_eq!(parse_play_scene(b""), None);
    }

    #[test]
    fn aliases_order_and_duplicates() {
        let l =
            parse_play_scene(b"LayoutCount=9\nwnd3=C\nWINDOW1=A\nWindow1=B\nWindowX=Z\n").unwrap();
        assert_eq!(l.slots, vec![(1, "A".into()), (3, "C".into())]);
    }
}
