use super::*;

#[test]
fn audio_is_off_by_default_and_round_trips() {
    let c: Config = toml::from_str("version = 2\n").unwrap();
    assert!(c.audio.is_default());
    let id = DeviceId::new("lan:one");
    let mut audio = AudioConfig::default();
    audio.set_camera(
        &id,
        CameraAudio {
            speech: true,
            sensitivity: AudioSensitivity::High,
            cooldown_s: 120,
        },
    );
    let c = Config {
        audio,
        ..Config::default()
    };
    let back: Config = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
    assert_eq!(back.audio.camera(&id).cooldown_s, 120);
    assert!(back.audio.camera(&id).speech);
}

#[test]
fn areas_wrong_top_level_type_does_not_corrupt_config() {
    let c: Config =
        toml::from_str("version = 2\nareas = \"not-a-list\"\nmap_cameras = \"not-a-table\"\n")
            .unwrap();
    assert!(c.areas.is_empty());
    assert!(c.map_cameras.is_empty());
}
