//! ADR-0079 S2 at the app's boundary: the per-camera speech switch, a fake packet source, and a
//! default build that never starts the analyzer.
//!
//! `TileHandle::set_analyzer` exists, but the app does not call it yet, nothing turns an alert into
//! `Msg::LocalAlarm`, and no public API injects packets into a tile. So the preview test checks
//! the switch and the analyzer's alert one after the other and stops there: it does not prove that
//! a Speech alarm reaches the app.
#![cfg(windows)]
#![allow(unsafe_code)]
// A test helper that cannot set up its camera or runtime has nothing left to check.
#![allow(clippy::expect_used)]

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use camdeck_app::composition::{Runtime, apply};
use camdeck_app::state::{AppState, Msg, update};
use camdeck_config::model::{CameraAudio, CameraConfig, Config, Layout};
use camdeck_config::paths::DataDir;
use camdeck_config::store::ConfigStore;
use camdeck_core::ids::{DeviceId, ProviderId};
use camdeck_core::secret::InMemorySecretStore;
use camdeck_lan::provider::LanProvider;

/// Name of the analyzer's worker thread. Its decoder lives on that thread, so no such thread
/// means no analyzer decoder either.
const ANALYZER_THREAD: &str = "peeper-audio-analyzer";
const POLL: Duration = Duration::from_millis(50);
const TIMEOUT: Duration = Duration::from_secs(10);

/// The thread probe sees the whole process, so only one test may run at a time.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    assert!(
        wait_until(|| threads::count(ANALYZER_THREAD) == 0),
        "an earlier test left an analyzer thread behind"
    );
    guard
}

/// Polls `done` until it holds; false after [`TIMEOUT`].
fn wait_until(mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + TIMEOUT;
    while !done() {
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(POLL);
    }
    true
}

fn opted_in() -> CameraAudio {
    CameraAudio {
        speech: true,
        ..CameraAudio::default()
    }
}

/// The app's state and runtime with one camera that is offline, without a window.
struct Rig {
    rt: Runtime,
    state: AppState,
    id: DeviceId,
    // Dropped after `rt`, whose tasks and files they hold.
    _tokio: tokio::runtime::Runtime,
    _home: tempfile::TempDir,
}

impl Rig {
    /// `audio` is what `config.toml` already holds for the camera when the app starts.
    fn new(audio: CameraAudio) -> Self {
        let tokio = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");
        let id = DeviceId::lan("speech-cam");
        let mut camera = CameraConfig::new(
            id.clone(),
            "Speech camera",
            ProviderId::lan(),
            "generic".into(),
            "127.0.0.1",
        );
        // Nothing listens on port 1.
        camera.rtsp_port = 1;
        camera.onvif_port = 1;
        camera.main_path = Some("/live".into());
        let mut config = Config {
            camera: vec![camera],
            ..Config::default()
        };
        config.audio.set_camera(&id, audio);

        let home = tempfile::tempdir().expect("data folder");
        let dir = DataDir::resolve(
            Some(home.path().join("data").into()),
            Path::new("E:\\unused"),
        );
        let store = Arc::new(ConfigStore::new(dir.clone()));
        store.save_config(&config).expect("save config");
        let state = AppState::new(&dir, &store.load_config().value, Layout::default());

        let secrets = Arc::new(InMemorySecretStore::new());
        let lan = Arc::new(LanProvider::new(secrets.clone(), None));
        let rt = Runtime::new(
            tokio.handle().clone(),
            store,
            secrets,
            lan,
            home.path().join("bridges"),
        );
        rt.sync_lan(&state);
        Self {
            rt,
            state,
            id,
            _tokio: tokio,
            _home: home,
        }
    }

    /// Reduces `msg`, runs its effects as the app does each frame, and returns their number.
    fn dispatch(&mut self, msg: Msg) -> usize {
        let effects = update(&mut self.state, msg);
        let count = effects.len();
        for effect in effects {
            apply(effect, &self.state, &mut self.rt);
        }
        count
    }

    fn saved_audio(&self) -> CameraAudio {
        self.rt.config.load_config().value.audio.camera(&self.id)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.rt.shutdown();
    }
}

#[cfg(feature = "preview")]
#[test]
fn the_speech_switch_is_saved_and_fake_packets_raise_one_alert() {
    use camdeck_media::audio::AudioAnalyzer;

    let _serial = serial();
    let mut rig = Rig::new(CameraAudio::default());
    let id = rig.id.clone();
    rig.dispatch(Msg::SetCameraAudio(id, opted_in()));
    assert_eq!(rig.saved_audio(), opted_in());

    let (alerts, alerted) = mpsc::channel();
    let analyzer = AudioAnalyzer::new(move |snapshot| {
        if snapshot.alert {
            // The receiver outlives the analyzer.
            let _ = alerts.send(());
        }
    })
    .expect("start analyzer");
    fake_packets::play(&analyzer);

    assert!(alerted.recv_timeout(TIMEOUT).is_ok(), "no speech alert");
    assert!(alerted.try_recv().is_err(), "the cooldown allows one alert");
    assert_eq!(threads::count(ANALYZER_THREAD), 1);

    drop(analyzer);
    assert!(
        wait_until(|| threads::count(ANALYZER_THREAD) == 0),
        "the analyzer thread outlived its subscriber"
    );
}

#[cfg(not(feature = "preview"))]
#[test]
fn a_default_build_ignores_the_speech_switch() {
    let _serial = serial();
    let mut rig = Rig::new(CameraAudio::default());
    let id = rig.id.clone();
    assert!(!rig.state.preview);

    assert_eq!(rig.dispatch(Msg::SetCameraAudio(id.clone(), opted_in())), 0);

    assert_eq!(rig.state.settings.audio.camera(&id), CameraAudio::default());
    assert_eq!(rig.saved_audio(), CameraAudio::default());
}

/// A config written by a preview build must not start the analyzer in a default build. The
/// camera is offline, so this covers starting the tile, not an open session.
#[cfg(not(feature = "preview"))]
#[test]
fn a_default_build_starts_no_analyzer_for_a_saved_opt_in() {
    let _serial = serial();
    let mut rig = Rig::new(opted_in());
    assert_eq!(rig.state.settings.audio.camera(&rig.id), opted_in());

    rig.rt.start_all(&rig.state);

    let until = Instant::now() + Duration::from_secs(1);
    while Instant::now() < until {
        assert_eq!(threads::count(ANALYZER_THREAD), 0);
        thread::sleep(POLL);
    }
}

/// The default-build tests are compiled out of a preview build, so they cannot notice `preview`
/// becoming a default feature. This one runs in every build.
#[test]
fn preview_is_not_a_default_feature() {
    for manifest in [
        include_str!("../Cargo.toml"),
        include_str!("../../camdeck-media/Cargo.toml"),
    ] {
        let features = manifest
            .split("\n[")
            .find(|table| table.starts_with("features]"))
            .expect("features table");
        assert!(features.lines().any(|line| line.starts_with("preview = ")));
        // Neither crate has default features. Whoever adds some must recheck this test.
        assert!(!features.lines().any(|line| line.starts_with("default")));
    }
}

/// Without this, a broken probe would make every "no analyzer thread" check pass.
#[test]
fn the_thread_probe_sees_a_thread_with_the_analyzer_name() {
    let _serial = serial();
    let (stop, stopped) = mpsc::channel::<()>();
    let worker = thread::Builder::new()
        .name(ANALYZER_THREAD.into())
        .spawn(move || {
            // Returns when `stop` is dropped.
            let _ = stopped.recv();
        })
        .expect("spawn thread");

    assert!(wait_until(|| threads::count(ANALYZER_THREAD) == 1));

    drop(stop);
    worker.join().expect("join thread");
    assert!(wait_until(|| threads::count(ANALYZER_THREAD) == 0));
}

/// Mu-law packets in real time: the analyzer drops packets that arrive faster than it works.
#[cfg(feature = "preview")]
mod fake_packets {
    use std::thread;
    use std::time::Duration;

    use camdeck_media::audio::{AudioAnalyzer, AudioCodec, AudioPacket};

    /// 1.2 s: longer than the second the detector needs to learn the noise floor.
    const QUIET_PACKETS: usize = 60;
    /// 3 s: twice the speech an alert needs.
    const SPEECH_PACKETS: usize = 150;
    /// 10 ms at 8 kHz; a packet is two of these.
    const HALF_PACKET: usize = 80;

    pub fn play(analyzer: &AudioAnalyzer) {
        for n in 0..QUIET_PACKETS + SPEECH_PACKETS {
            // Near silence, or a level that jumps by 12 dB every 10 ms: a steady level would
            // count as noise, not speech.
            let (first, second) = if n < QUIET_PACKETS {
                (0xFE, 0xFE)
            } else {
                (0x90, 0xB0)
            };
            analyzer.push(AudioPacket {
                codec: AudioCodec::Mulaw,
                data: [vec![first; HALF_PACKET], vec![second; HALF_PACKET]].concat(),
                pts_us: None,
            });
            thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Counts this process's threads by name.
mod threads {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::System::Threading::{
        GetCurrentProcessId, GetThreadDescription, OpenThread, THREAD_QUERY_LIMITED_INFORMATION,
    };

    const TH32CS_SNAPTHREAD: u32 = 4;

    #[repr(C)]
    #[derive(Default)]
    #[allow(non_snake_case)]
    struct THREADENTRY32 {
        dwSize: u32,
        cntUsage: u32,
        th32ThreadID: u32,
        th32OwnerProcessID: u32,
        tpBasePri: i32,
        tpDeltaPri: i32,
        dwFlags: u32,
    }

    // The `windows` feature for ToolHelp is not enabled in this crate; three kernel32 functions
    // do not justify it.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> HANDLE;
        fn Thread32First(snapshot: HANDLE, entry: *mut THREADENTRY32) -> i32;
        fn Thread32Next(snapshot: HANDLE, entry: *mut THREADENTRY32) -> i32;
    }

    pub fn count(name: &str) -> usize {
        ids()
            .into_iter()
            .filter(|id| thread_name(*id).as_deref() == Some(name))
            .count()
    }

    fn ids() -> Vec<u32> {
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..THREADENTRY32::default()
        };
        let mut ids = Vec::new();
        // SAFETY: `entry` has the documented layout and size and outlives every call; the
        // snapshot is checked before use and closed once.
        unsafe {
            let process = GetCurrentProcessId();
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            assert!(!snapshot.is_invalid(), "thread snapshot");
            let mut more = Thread32First(snapshot, &mut entry);
            while more != 0 {
                if entry.th32OwnerProcessID == process {
                    ids.push(entry.th32ThreadID);
                }
                more = Thread32Next(snapshot, &mut entry);
            }
            CloseHandle(snapshot).expect("close snapshot");
        }
        ids
    }

    /// `None` when the thread has ended since the snapshot.
    fn thread_name(id: u32) -> Option<String> {
        // SAFETY: the handle is valid until it is closed here; the description is a
        // NUL-terminated string that this function owns and frees once, after copying it.
        unsafe {
            let thread = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, id).ok()?;
            let description = GetThreadDescription(thread);
            CloseHandle(thread).expect("close thread");
            let description = description.ok()?;
            let name = description.to_string().ok();
            LocalFree(Some(HLOCAL(description.0.cast())));
            name
        }
    }
}
