//! Composition: config to providers to media.
//!
//! [`apply`] executes the reducer's [`Effect`]s against a [`Runtime`]: it saves config and
//! layout, starts and stops tile runners, forwards PTZ, snapshot and bridge operations, and
//! reports asynchronous outcomes back to the UI as [`Msg`]s.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use camdeck_bridge::host::manifest::discover;
use camdeck_bridge::host::provider::{BridgeProvider, device_key_ref};
use camdeck_config::import_done::write_import_done;
use camdeck_core::caps::{Capabilities, StreamId};
use camdeck_core::error::Error;
use camdeck_core::frame::FrameSlot;
use camdeck_core::ids::{AlarmId, DeviceId, ProviderKind};
use camdeck_core::secret::{SecretError, SecretString};
use camdeck_core::sync::lock;
use camdeck_core::traits::{
    Device, PlaybackSource, Preset, Provider, ProviderEvent, ProviderHealth, Snapshot, SourceOpener,
};
use camdeck_lan::device::LanDevice;
use camdeck_media::runner::{TileHandle, TileRunner};
use tokio::sync::{broadcast, watch};

use crate::i18n;
use crate::state::{AccountOp, AppState, BannerKind, Effect, Msg, PlaybackListError, RecordEvent};
use crate::ui::TileSource;

mod alarms;
mod clip;
mod cloud;
mod detection_area;
mod maintenance;
mod pan_measure;
mod preset_names;
mod ptz_fallback;
mod ptz_observer;
pub(crate) mod ptz_routing;
mod quick;
mod records;
mod runtime;
mod scan;
mod sitemap;
mod snapshot_batch;
mod talk;
mod tile_follow;
mod tile_route;
mod tiles;

pub use cloud::CloudDevices;
use preset_names::NameSource;
use ptz_fallback::ptz;
pub use ptz_observer::sync_ptz_observers;
pub use runtime::{BridgeRt, Runtime, health_watch, lan_configs};
use runtime::{LoginMaps, Notifier, on_login_step, on_login_submitted};
pub use talk::{probe_device, probe_report};
use tiles::{DeviceSnapshot, PlaybackOpener, PlaybackTile, not_playback};
pub use tiles::{TileDevice, Tiles, ffmpeg_missing_view, opener_for};

pub use ptz_routing::{
    CloudCandidate, PTZ_TIMEOUT, PlaybackCandidate, PtzRoute, group_by_serial,
    match_cloud_by_serial, match_cloud_playback_by_serial, normalize_serial, ptz_route,
    serials_match,
};

fn unix_to_system_time(unix: i64) -> SystemTime {
    if unix >= 0 {
        SystemTime::UNIX_EPOCH + Duration::from_secs(unix as u64)
    } else {
        SystemTime::UNIX_EPOCH - Duration::from_secs(unix.unsigned_abs())
    }
}

fn system_time_to_unix(t: SystemTime) -> i64 {
    match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    }
}

fn start_tile(state: &AppState, rt: &mut Runtime, id: DeviceId) {
    start_tile_keeping(state, rt, id, None);
}

/// [`start_tile`], carrying `secret` (a password typed for this session) through the stop
/// that clears the tile's session state, so a restart does not ask for it again.
///
/// If the tile does not start (unknown camera, no FFmpeg, its device or bridge not loaded),
/// the password is dropped: it belongs to a running tile, and nothing else would clear it.
pub(super) fn start_tile_keeping(
    state: &AppState,
    rt: &mut Runtime,
    id: DeviceId,
    secret: Option<SecretString>,
) {
    rt.tiles.stop(&id);
    if let Some(secret) = secret {
        rt.tiles.ephemeral.insert(id.clone(), secret);
    }
    if !spawn_tile(state, rt, id.clone()) {
        rt.tiles.ephemeral.remove(&id);
    }
}

/// Opens the pipeline of tile `id`, which [`start_tile_keeping`] has just stopped. False when
/// the tile did not start.
fn spawn_tile(state: &AppState, rt: &mut Runtime, id: DeviceId) -> bool {
    let Some(cam) = state.camera(&id) else {
        tracing::warn!("start requested for an unknown camera");
        return false;
    };
    if !rt.ffmpeg_ok {
        rt.tiles.mark_ffmpeg_missing(id);
        return false;
    }
    let kind = cam.provider.kind();
    let mut lan_dev = None;
    let (dev, health, events): (_, _, broadcast::Receiver<ProviderEvent>) =
        if kind == Some(ProviderKind::Lan) {
            let Some(d) = rt.lan.device(&id) else {
                tracing::warn!("LAN camera is not loaded");
                return false;
            };
            lan_dev = Some(d.clone());
            let d: Arc<dyn Device> = d;
            (
                TileDevice::ready(d),
                rt.lan_health.subscribe(),
                rt.lan.subscribe(),
            )
        } else if let Some(b) = kind
            .as_ref()
            .and_then(ProviderKind::bridge_id)
            .and_then(|b| rt.bridges.get(b.as_str()))
        {
            let p: Arc<dyn Provider> = b.provider.clone();
            (
                TileDevice::lazy(id.clone(), p),
                b.health.clone(),
                b.provider.subscribe(),
            )
        } else {
            // The bridge is not running (yet); `start_bridge` starts its tiles.
            return false;
        };
    let decode = state.settings.decode;
    let gpu = rt.ensure_gpu(decode, state.settings.decode_adapter.as_deref());
    // Every tile opens on the main stream; a chosen sub stream is tried in the background.
    let chosen = state.chosen.get(&id).cloned().unwrap_or(StreamId::Main);
    rt.tiles.devices.insert(id.clone(), dev.clone());
    if let Some(lan) = lan_dev {
        if needs_probe(&lan.capabilities(), lan.ptz_probe_failed()) {
            rt.handle.spawn(probe_lan(
                id.clone(),
                lan.clone(),
                dev.clone(),
                rt.tiles.cloud.clone(),
                rt.notifier(),
            ));
        }
        rt.tiles.lan.insert(id.clone(), lan);
        if let Some(main) = rt.tiles.opener(&id, talk::TALK_STREAM) {
            rt.handle.spawn(talk::probe(
                id.clone(),
                main,
                rt.store.clone(),
                rt.tiles.talk_probes.clone(),
                rt.tiles.talk_live.clone(),
                rt.notifier(),
            ));
        }
    }
    let Some(opener) = rt.tiles.opener(&id, StreamId::Main) else {
        return false;
    };
    let upgrade = (chosen != StreamId::Main)
        .then(|| rt.tiles.opener(&id, chosen.clone()))
        .flatten();
    let slot = Arc::new(FrameSlot::default());
    let snap: Arc<dyn Snapshot> = Arc::new(DeviceSnapshot(dev));
    let _enter = rt.handle.enter();
    let handle = TileRunner::spawn(
        opener,
        rt.store.clone(),
        health,
        gpu,
        decode,
        rt.env_cpu,
        events,
        Some(snap),
        slot.clone(),
        rt.repaint.clone(),
    );
    if let Some(o) = upgrade {
        handle.switch_stream_to(o, chosen);
    }
    rt.tiles.watches.insert(id.clone(), handle.state());
    rt.tiles.slots.insert(id.clone(), slot);
    rt.tiles.insert_handle(id, handle);
    true
}

/// `config.toml` from `state`, keeping the bridge accounts already on disk: bridges save
/// them directly through [`ConfigStore`](camdeck_config::store::ConfigStore)'s
/// [`BridgeAccountStore`](camdeck_bridge::host::provider::BridgeAccountStore) impl, so the copy in
/// `state` may be stale.
fn save_config(state: &AppState, rt: &Runtime, n: &Notifier) {
    let result = rt.config.modify_config(|disk| {
        let mut config = state.to_config();
        for (id, b) in &mut config.bridges {
            b.accounts = disk
                .bridges
                .get(id)
                .map(|d| d.accounts.clone())
                .unwrap_or_default();
        }
        for (id, d) in disk.bridges.clone() {
            config.bridges.entry(id).or_insert(d);
        }
        *disk = config;
    });
    if let Err(e) = result {
        tracing::warn!(error = %e, "saving config.toml failed");
        n.banner(BannerKind::Warning, i18n::settings_save_failed());
    }
}

fn bridge(rt: &Runtime, id: &str, n: &Notifier) -> Option<Arc<BridgeProvider>> {
    let p = rt.bridges.get(id).map(|b| b.provider.clone());
    if p.is_none() {
        n.banner(BannerKind::Warning, i18n::bridge_not_running(id));
    }
    p
}

/// A LAN camera is probed when its tile starts unless an earlier probe already detected
/// its capabilities; without a probe its PTZ controls never appear.
pub(crate) fn needs_probe(caps: &Capabilities, ptz_probe_failed: bool) -> bool {
    caps.probed_at.is_none() || ptz_probe_failed
}

/// Probes a LAN camera, then loads its presets: the fetch made when the tile went live
/// ran before the probe knew about PTZ. The presets come from the cloud device when the probe
/// found no working ONVIF PTZ and the camera's serial matches one. The device logs every
/// failed step itself.
async fn probe_lan(
    id: DeviceId,
    lan: Arc<LanDevice>,
    dev: Arc<TileDevice>,
    cloud: CloudDevices,
    n: Notifier,
) {
    // A failed probe may still have set the PTZ-failed flag the route depends on.
    let _ = lan.probe().await;
    let names = tile_route::preset_names_of(&lan, &dev, &cloud);
    let from = tile_route::preset_device_of(&lan, &dev, &cloud);
    if let Some((list, cloud_named)) = fetch_named_presets_tracked(from, names).await {
        n.send(Msg::PresetsLoaded(id.clone(), list));
        n.send(Msg::PresetCloudNames(id, cloud_named));
        return;
    }
    // The tile reads capabilities and the PTZ hint each frame.
    (n.repaint)();
}

/// Writes a preset name through to the camera or cloud. The name is already saved locally; when
/// the provider cannot store it (or fails), the user is told it lives only in Peeper.
async fn rename_preset_remote(
    id: DeviceId,
    dev: Arc<TileDevice>,
    names: Option<NameSource>,
    preset: camdeck_core::ids::PresetId,
    name: String,
    n: Notifier,
) {
    let res = async {
        let d = dev.get().await?;
        let p = d.ptz().ok_or(Error::NotSupported {
            capability: camdeck_core::caps::CapabilityKind::Ptz,
        })?;
        p.rename_preset(&preset, &name).await
    }
    .await;
    match res {
        Ok(()) => {
            let fetched = fetch_named_presets_tracked(dev, names).await;
            let (list, cloud_named) = match fetched {
                Some((list, cloud_named)) => (Some(list), Some(cloud_named)),
                None => (None, None),
            };
            n.send(Msg::PresetRenamed {
                device: id.clone(),
                list,
            });
            if let Some(cloud_named) = cloud_named {
                n.send(Msg::PresetCloudNames(id, cloud_named));
            }
        }
        Err(Error::NotSupported { .. }) => {
            n.banner(BannerKind::Info, i18n::ptz_preset_rename_local_only());
        }
        Err(e) => {
            ptz_fallback::warn_failed("renaming PTZ preset failed", &e, "presets");
            n.banner(BannerKind::Warning, i18n::ptz_preset_rename_failed(&e));
        }
    }
}

/// The presets of a tile's device with blank names filled from its cloud twin `names`, plus
/// the IDs whose names came from the cloud twin; `None` without the presets capability or on error.
async fn fetch_named_presets_tracked(
    dev: Arc<TileDevice>,
    names: Option<NameSource>,
) -> Option<(
    Vec<Preset>,
    std::collections::HashSet<camdeck_core::ids::PresetId>,
)> {
    let list = fetch_presets(dev).await?;
    Some(preset_names::with_cloud_names_tracked(list, names.as_ref()).await)
}

#[cfg(test)]
async fn fetch_named_presets(
    dev: Arc<TileDevice>,
    names: Option<NameSource>,
) -> Option<Vec<Preset>> {
    fetch_named_presets_tracked(dev, names)
        .await
        .map(|(l, _)| l)
}

/// The presets of a tile's device; `None` without the presets capability or on error.
async fn fetch_presets(dev: Arc<TileDevice>) -> Option<Vec<Preset>> {
    let dev = dev.get().await.ok()?;
    if !dev.capabilities().ptz.is_some_and(|p| p.presets) {
        return None;
    }
    match dev.ptz()?.presets().await {
        Ok(list) => Some(list),
        Err(e) => {
            ptz_fallback::warn_failed("fetching PTZ presets failed", &e, "presets");
            None
        }
    }
}

/// Executes one scheduled preset move through the device's PTZ preset path.
///
/// The camera's preset list is fetched first and the scheduled number is resolved against it; a
/// number the camera does not have is reported as a failure and never moved to (no guessing).
/// Failures are logged at `warn` via [`ptz_fallback::warn_failed`] (no secrets, no serials, no
/// raw device ids) and reported back to the notification centre.
async fn run_scheduled_goto(
    dev: Option<Arc<TileDevice>>,
    device: DeviceId,
    preset_number: u16,
    scheduled: camdeck_config::model::ScheduleTime,
    n: Notifier,
) {
    let res = match dev {
        None => Err(Error::Offline { device: None }),
        Some(dev) => {
            async {
                let d = dev.get().await?;
                if !d.capabilities().ptz.is_some_and(|p| p.presets) {
                    return Err(Error::NotSupported {
                        capability: camdeck_core::caps::CapabilityKind::Ptz,
                    });
                }
                let p = d.ptz().ok_or(Error::NotSupported {
                    capability: camdeck_core::caps::CapabilityKind::Ptz,
                })?;
                let known = p.presets().await?;
                let preset_id = crate::preset_schedule::resolve_preset_id(&known, preset_number)
                    .ok_or_else(|| {
                        Error::Protocol(format!("preset #{preset_number} not found on the camera"))
                    })?;
                p.goto_preset(&preset_id).await.map(|()| preset_id)
            }
            .await
        }
    };
    match res {
        Ok(preset_id) => {
            tracing::info!(
                preset = preset_number,
                scheduled = %scheduled,
                "scheduled PTZ preset moved"
            );
            n.send(Msg::ScheduledPresetReached(device, preset_id));
        }
        Err(e) => {
            ptz_fallback::warn_failed("scheduled PTZ preset failed", &e, "schedule");
            n.send(Msg::PresetScheduleFailed {
                device,
                preset: preset_number,
                scheduled,
                error: e,
                at: SystemTime::now(),
            });
        }
    }
}

/// Downloads `release` into `dir` with retries, sends [`Msg::UpdateProgress`] about every
/// percent, and checks that the file is a Peeper MSI (ADR-0039). A wrong package is deleted.
/// The MSI must carry a minisign signature by `key` (ADR-0057).
fn download_update(
    http: &dyn crate::update::Http,
    msi_api: &dyn crate::update::install::MsiApi,
    release: &crate::update::Release,
    dir: &Path,
    key: &minisign_verify::PublicKey,
    send: &dyn Fn(Msg),
    pause: &dyn Fn(std::time::Duration),
) -> Result<crate::update::VerifiedMsi, crate::update::UpdateError> {
    let step = (release.msi.size / 100).max(1);
    let mut last: Option<u64> = None;
    let mut progress = |done: u64| {
        if last.is_none_or(|l| done < l || done - l >= step || done == release.msi.size) {
            last = Some(done);
            send(Msg::UpdateProgress(done));
        }
    };
    let msi = crate::update::download_with_retry(http, release, dir, key, &mut progress, pause)?;
    if let Err(e) = crate::update::install::verify_package(msi_api, &msi.path) {
        let _ = std::fs::remove_file(&msi.path);
        return Err(e);
    }
    Ok(msi)
}

/// Checks the staged MSI again and starts the update helper: it waits for this process to
/// end, upgrades the install folder `peeper.exe` runs from and starts Peeper again.
fn start_install(
    rt: &Runtime,
    msi: &crate::update::VerifiedMsi,
) -> Result<(), crate::update::UpdateError> {
    use crate::update::{UpdateError, helper, install};
    crate::update::reverify(msi)?;
    install::verify_package(&*rt.msi, &msi.path)?;
    let registered = rt.msi.registered_folder();
    let (folder, disagree) = install::install_folder(&rt.exe_path, registered.as_deref());
    if disagree {
        tracing::warn!(
            "Peeper runs from another folder than Windows Installer registered; updating the running one"
        );
    }
    let version = crate::update::staged_version(&msi.path).ok_or(UpdateError::WrongPackage)?;
    let updates = crate::update::updates_dir(rt.data_dir().root());
    let plan = helper::Plan {
        msi: msi.path.clone(),
        sig: crate::update::release_key::signature_path(&msi.path),
        folder,
        wait_pid: std::process::id(),
        log: rt.data_dir().logs().join(format!("update-{version}.log")),
        report: updates.join(helper::REPORT_FILE),
        version,
        sha256: msi.sha256.clone(),
    };
    (rt.start_helper)(&plan).map_err(|e| UpdateError::Io(e.to_string()))
}

/// Unix time now, in seconds.
fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

/// Executes one effect of [`crate::state::update`].
pub fn apply(effect: Effect, state: &AppState, rt: &mut Runtime) {
    let n = rt.notifier();
    // Local mode ("Turn off cloud sync completely"): no sync effect reaches the service or the
    // keys, so the client never calls the backend, whatever the state layer asked for.
    if state.settings.cloud_off {
        match effect {
            Effect::SyncRestore
            | Effect::SyncCancelSignIn
            | Effect::SyncKeys(_)
            | Effect::SyncKeyView(_)
            | Effect::SyncMode(_)
            | Effect::SyncKeyAction(..)
            | Effect::SyncRun(_)
            | Effect::SyncPushRecords => return,
            Effect::SyncSignIn => {
                n.send(Msg::SyncSignedIn(Err(
                    crate::sync_flow::SyncError::Unavailable,
                )));
                return;
            }
            Effect::SyncSignOut { forget_data } => {
                // Nothing to end on a server; only this PC's leftovers go.
                if forget_data {
                    apply_effect(Effect::SyncForgetLocal, state, rt, n);
                }
                return;
            }
            // `SyncForgetLocal` sends nothing, so it runs as usual.
            other => return apply_effect(other, state, rt, n),
        }
    }
    apply_effect(effect, state, rt, n);
}

fn apply_effect(effect: Effect, state: &AppState, rt: &mut Runtime, n: Notifier) {
    match effect {
        Effect::SyncRestore => {
            let service = rt.sync.clone();
            rt.handle.spawn_blocking(move || {
                n.send(Msg::SyncRestored {
                    available: service.available(),
                    account: service.session(),
                });
            });
        }
        Effect::SyncSignIn => {
            let service = rt.sync.clone();
            rt.handle.spawn_blocking(move || {
                n.send(Msg::SyncSignedIn(crate::sync_flow::run_sign_in(&*service)));
            });
        }
        Effect::SyncCancelSignIn => rt.sync.cancel_sign_in(),
        Effect::SyncKeys(account) => {
            let keys = rt.sync_keys.clone();
            rt.handle.spawn_blocking(move || {
                let outcome = keys.prepare(&account);
                // Easy: a code the server now holds is not shown (ADR-0077).
                let outcome = crate::sync_flow::skip_saved_step(outcome, keys.escrow_status());
                n.send(Msg::SyncKeysReady(outcome));
            });
        }
        Effect::SyncMode(_) => {
            let keys = rt.sync_keys.clone();
            rt.handle.spawn_blocking(move || {
                let read = keys.mode().map(|mode| crate::sync_flow::ModeRead {
                    mode,
                    escrow: keys.escrow_status(),
                });
                n.send(Msg::SyncModeReady(read));
            });
        }
        Effect::SyncKeyView(account) => {
            let keys = rt.sync_keys.clone();
            rt.handle.spawn_blocking(move || {
                n.send(Msg::SyncKeyView(keys.view(&account)));
            });
        }
        Effect::SyncKeyAction(account, action) => {
            let keys = rt.sync_keys.clone();
            rt.handle.spawn_blocking(move || {
                n.send(Msg::SyncKeyDone(keys.act(&account, &action)));
            });
        }
        Effect::SyncRun(account) => records::run(state, rt, account),
        Effect::SyncPushRecords => records::push(state, rt),
        Effect::SyncSignOut { forget_data } => {
            records::signed_out(rt, forget_data);
            let service = rt.sync.clone();
            let keys = rt.sync_keys.clone();
            rt.handle.spawn_blocking(move || {
                service.sign_out();
                if forget_data {
                    keys.forget_all_local();
                } else {
                    keys.forget_local();
                }
            });
        }
        Effect::ForgetLanSecret(id) => records::forget_lan_secret(rt, &id),
        Effect::SyncForgetLocal => {
            records::forget(rt);
            let keys = rt.sync_keys.clone();
            rt.handle.spawn_blocking(move || keys.forget_all_local());
        }
        Effect::SaveConfig => {
            save_config(state, rt, &n);
            rt.sync_lan(state);
            records::saved(state, rt);
        }
        Effect::SaveLayout => {
            if let Err(e) = rt.config.save_layout(&state.layout) {
                tracing::warn!(error = %e, "saving layout.toml failed");
                n.banner(BannerKind::Warning, i18n::layout_save_failed());
            }
        }
        Effect::WriteImportDone(done) => {
            if let Err(e) = write_import_done(rt.data_dir(), &done) {
                tracing::warn!(error = %e, "writing import-done.toml failed");
            }
        }
        Effect::StartTile(id) => start_tile(state, rt, id),
        Effect::StopTile(id) => rt.tiles.stop(&id),
        Effect::ApplyDecoder => rt.restart_tiles(state),
        Effect::SwitchStream(id, stream) => {
            if let (Some(h), Some(o)) = (
                rt.tiles.handles.get(&id),
                rt.tiles.opener(&id, stream.clone()),
            ) {
                h.switch_stream_to(o, stream);
            }
        }
        Effect::RetryTile(id) => {
            if let Some(h) = rt.tiles.handles.get(&id) {
                h.retry();
            }
        }
        Effect::SetEphemeral(id, secret) => {
            let Some(h) = rt.tiles.handles.get(&id).cloned() else {
                return;
            };
            rt.tiles.ephemeral.insert(id.clone(), secret);
            // New openers for the main stream the tile opens on and the stream it wants.
            let Some(main) = rt.tiles.opener(&id, StreamId::Main) else {
                return;
            };
            h.switch_stream_to(main, StreamId::Main);
            let chosen = state.chosen.get(&id).cloned().unwrap_or(StreamId::Main);
            if chosen != StreamId::Main
                && let Some(o) = rt.tiles.opener(&id, chosen.clone())
            {
                h.switch_stream_to(o, chosen);
            }
            h.retry();
        }
        Effect::Ptz(id, cmd) => match cmd {
            crate::state::PtzCmd::SavePreset(name) => {
                if let Some(dev) = rt.tiles.preset_device(&id) {
                    let names = rt.tiles.preset_names(&id);
                    rt.handle.spawn(async move {
                        let res = async {
                            let d = dev.get().await?;
                            let p = d.ptz().ok_or(Error::NotSupported {
                                capability: camdeck_core::caps::CapabilityKind::Ptz,
                            })?;
                            p.set_preset(name.as_deref()).await
                        }
                        .await;
                        match res {
                            Ok(preset) => {
                                let (list, cloud_named) =
                                    match fetch_named_presets_tracked(dev, names).await {
                                        Some((list, cloud_named)) => {
                                            (Some(list), Some(cloud_named))
                                        }
                                        None => (None, None),
                                    };
                                n.send(Msg::PresetSaved {
                                    device: id.clone(),
                                    preset,
                                    name,
                                    list,
                                });
                                if let Some(cloud_named) = cloud_named {
                                    n.send(Msg::PresetCloudNames(id, cloud_named));
                                }
                            }
                            Err(e) => {
                                ptz_fallback::warn_failed(
                                    "saving PTZ preset failed",
                                    &e,
                                    "presets",
                                );
                                n.banner(BannerKind::Warning, i18n::ptz_preset_save_failed(&e));
                            }
                        }
                    });
                }
            }
            crate::state::PtzCmd::RenamePreset { preset, name } => {
                if let Some(dev) = rt.tiles.preset_device(&id) {
                    let names = rt.tiles.preset_names(&id);
                    rt.handle
                        .spawn(rename_preset_remote(id, dev, names, preset, name, n));
                }
            }
            crate::state::PtzCmd::DeletePreset(preset) => {
                if let Some(dev) = rt.tiles.preset_device(&id) {
                    let names = rt.tiles.preset_names(&id);
                    rt.handle.spawn(async move {
                        let res = async {
                            let d = dev.get().await?;
                            let p = d.ptz().ok_or(Error::NotSupported {
                                capability: camdeck_core::caps::CapabilityKind::Ptz,
                            })?;
                            p.remove_preset(&preset).await
                        }
                        .await;
                        match res {
                            Ok(()) => {
                                let (list, cloud_named) =
                                    match fetch_named_presets_tracked(dev, names).await {
                                        Some((list, cloud_named)) => {
                                            (Some(list), Some(cloud_named))
                                        }
                                        None => (None, None),
                                    };
                                n.send(Msg::PresetDeleted {
                                    device: id.clone(),
                                    preset,
                                    list,
                                });
                                if let Some(cloud_named) = cloud_named {
                                    n.send(Msg::PresetCloudNames(id, cloud_named));
                                }
                            }
                            Err(e) => {
                                ptz_fallback::warn_failed(
                                    "deleting PTZ preset failed",
                                    &e,
                                    "presets",
                                );
                                n.banner(BannerKind::Warning, i18n::ptz_preset_delete_failed(&e));
                            }
                        }
                    });
                }
            }
            cmd => {
                if let Some(dev) = rt.tiles.ptz_target(&id, &cmd) {
                    let fallback = rt.tiles.ptz_fallback(&id, &dev, n.clone());
                    let recovering = state.ptz_failures.is_failing(&id);
                    rt.handle
                        .spawn(ptz(id, dev, cmd, n.clone(), fallback, recovering));
                }
            }
        },
        Effect::ScheduledGotoPreset {
            device,
            preset_number,
            scheduled,
        } => {
            let dev = rt.tiles.preset_device(&device);
            rt.handle
                .spawn(run_scheduled_goto(dev, device, preset_number, scheduled, n));
        }
        Effect::FetchPresets(id) => {
            if let Some(dev) = rt.tiles.preset_device(&id) {
                let names = rt.tiles.preset_names(&id);
                rt.handle.spawn(async move {
                    if let Some((list, cloud_named)) = fetch_named_presets_tracked(dev, names).await
                    {
                        n.send(Msg::PresetsLoaded(id.clone(), list));
                        n.send(Msg::PresetCloudNames(id, cloud_named));
                    }
                });
            }
        }
        Effect::CapturePresetThumb { device, preset } => {
            let Some(h) = rt.tiles.handles.get(&device).cloned() else {
                return;
            };
            let root = rt.data_dir().preset_thumbs();
            rt.handle.spawn(async move {
                // Taken before the frame: a delete that lands while the frame is grabbed or
                // encoded makes the write below a no-op.
                let token = crate::preset_thumbs::begin_capture(&root, &device, &preset);
                let Ok(jpeg) = h.frame_jpeg().await else {
                    return;
                };
                let dev_save = device.clone();
                let preset_save = preset.clone();
                let saved = tokio::task::spawn_blocking(move || {
                    crate::preset_thumbs::save_thumbnail_if_current(
                        &root,
                        &dev_save,
                        &preset_save,
                        &jpeg,
                        token,
                    )
                })
                .await
                .ok()
                .flatten();
                if let Some(pixels) = saved {
                    n.send(Msg::PresetThumbReady {
                        device,
                        preset,
                        pixels,
                    });
                }
            });
        }
        Effect::CapturePresetThumbAfter {
            device,
            preset,
            moves,
            delay,
        } => {
            rt.handle.spawn(async move {
                tokio::time::sleep(delay).await;
                n.send(Msg::PresetThumbSettleDue {
                    device,
                    preset,
                    moves,
                });
            });
        }
        Effect::DeletePresetThumb { device, preset } => {
            let root = rt.data_dir().preset_thumbs();
            rt.handle.spawn_blocking(move || {
                crate::preset_thumbs::delete_preset(&root, &device, &preset);
            });
        }
        Effect::DeleteCameraPresetThumbs(device) => {
            let root = rt.data_dir().preset_thumbs();
            rt.handle.spawn_blocking(move || {
                crate::preset_thumbs::delete_camera(&root, &device);
            });
        }
        Effect::DeleteDeviceKey(device) => {
            let store = rt.store.clone();
            rt.handle.spawn_blocking(move || {
                let key = device_key_ref(&device);
                if let Err(error) = store.delete(&key)
                    && !matches!(error, SecretError::NotFound)
                {
                    tracing::warn!("could not delete a removed camera's verification code");
                }
            });
        }
        Effect::SyncPresetThumbs { device, keep } => {
            let root = rt.data_dir().preset_thumbs();
            rt.handle.spawn(async move {
                let dev_io = device.clone();
                let loaded = tokio::task::spawn_blocking(move || {
                    crate::preset_thumbs::prune_camera(&root, &dev_io, &keep);
                    let mut out = Vec::new();
                    for preset in keep {
                        if let Some(px) =
                            crate::preset_thumbs::load_thumbnail(&root, &dev_io, &preset)
                        {
                            out.push((preset, px));
                        }
                    }
                    out
                })
                .await
                .unwrap_or_default();
                if !loaded.is_empty() {
                    n.send(Msg::PresetThumbsRestored {
                        device,
                        thumbs: loaded,
                    });
                }
            });
        }
        Effect::StartRecording(id, name, dir) => {
            let Some(h) = rt.tiles.handles.get(&id).cloned() else {
                return;
            };
            match h.start_recording(&name, &dir) {
                Ok(()) => {
                    rt.tiles.watch_recording(id.clone(), h);
                    n.send(Msg::Recording(
                        id,
                        RecordEvent::Started(std::time::Instant::now()),
                    ));
                }
                Err(e) => n.send(Msg::Recording(id, RecordEvent::Failed(e))),
            }
        }
        Effect::StartTalk(id, seq) => {
            if let Some((_, h)) = rt.tiles.talk.take() {
                h.abort();
            }
            let Some(opener) = rt.tiles.opener(&id, talk::TALK_STREAM) else {
                n.send(Msg::TalkUpdate(
                    id,
                    seq,
                    crate::talk::TalkUpdate::Failed(crate::talk::TalkFailure::Failed),
                ));
                return;
            };
            let mic = Arc::new(camdeck_media::talk::capture::WasapiMic);
            let alive = talk::LiveGuard::new(&rt.tiles.talk_live, id.clone(), seq);
            let task = rt.handle.spawn(talk::run(
                id.clone(),
                seq,
                opener,
                rt.store.clone(),
                mic,
                n,
                alive,
            ));
            rt.tiles.talk = Some((id, task.abort_handle()));
        }
        Effect::StopTalk(id) => rt.tiles.stop_talk(&id),
        Effect::QuickRead(id, only) => quick::read(rt, id, only, n),
        Effect::QuickSet(id, c, on, seq) => quick::set(rt, id, c, on, seq, n),
        Effect::QuickWatchSiren(id, seq, delay) => quick::watch_siren(rt, id, seq, delay, n),
        Effect::CamSettingsRead(id) => quick::read_settings(rt, id, n),
        Effect::AreaRead(id) => detection_area::read(rt, id, n),
        Effect::AreaSet(id, area, seq) => detection_area::set(rt, id, area, seq, n),
        Effect::AreaSyncAfter(id, moves, delay) => {
            detection_area::sync_after(rt, id, moves, delay, n)
        }
        Effect::AreaSyncPush(id, area, seq) => detection_area::push(rt, id, area, seq, n),
        Effect::MaintStorage(id) => maintenance::read_storage(rt, id, n),
        Effect::MaintReboot(id) => maintenance::reboot(rt, id, n),
        Effect::MaintSchedule(id, seq, d) => maintenance::schedule(rt, id, seq, d, n),
        Effect::CamSettingsSet(id, key, val, seq) => quick::set_setting(rt, id, key, val, seq, n),
        Effect::StopRecording(id) => {
            if let Some(h) = rt.tiles.handles.get(&id) {
                h.stop_recording();
            }
        }
        Effect::SnapshotBatch(ids, dir) => snapshot_batch::run(rt, state, ids, dir, n),
        Effect::Sitemap(e) => sitemap::run(rt, state, e, n),
        Effect::Scan(e) => scan::run(rt, state, e, n),
        Effect::Snapshot(id, dir) => snapshot_batch::one(rt, state, id, dir, n),
        Effect::ResumeAll => snapshot_batch::resume_all(rt),
        Effect::PanMeasure(e) => pan_measure::run(rt, state, e, n),
        Effect::ActivateWindow => {
            if let Some(f) = &rt.activate {
                f();
            }
        }
        Effect::ReadRunOnStartup => {
            n.send(Msg::RunOnStartupIs(crate::autostart::is_enabled(
                &*rt.run_key,
            )));
        }
        Effect::SetRunOnStartup(on) => {
            if let Err(e) = crate::autostart::set_enabled_with_options(
                &*rt.run_key,
                &rt.exe_path,
                on,
                state.settings.start_minimized,
            ) {
                tracing::warn!(error = %e, "changing the Windows start-up setting failed");
                n.banner(
                    BannerKind::Warning,
                    i18n::t(i18n::Key::SettingsRunOnStartupFailed),
                );
            }
            // Show what Windows will really do, also after a failure.
            n.send(Msg::RunOnStartupIs(crate::autostart::is_enabled(
                &*rt.run_key,
            )));
        }
        Effect::CheckUpdate(manual) => {
            let http = rt.http.clone();
            let metered = rt.metered.clone();
            rt.handle.spawn_blocking(move || {
                let result = crate::update::check(&*http, crate::update::Version::current());
                n.send(Msg::UpdateChecked {
                    manual,
                    now: unix_now(),
                    metered: metered(),
                    result,
                });
            });
        }
        Effect::DownloadUpdate(release) => {
            let http = rt.http.clone();
            let msi_api = rt.msi.clone();
            let dir = crate::update::updates_dir(rt.data_dir().root());
            rt.handle.spawn_blocking(move || {
                // No pinned release key means no install at all (fails closed, ADR-0057).
                let result = crate::update::release_key::pinned().and_then(|key| {
                    download_update(
                        &*http,
                        &*msi_api,
                        &release,
                        &dir,
                        &key,
                        &|m| n.send(m),
                        &|d| std::thread::sleep(d),
                    )
                });
                n.send(Msg::UpdateDownloaded(result));
            });
        }
        Effect::InstallUpdate(msi) => match start_install(rt, &msi) {
            Ok(()) => {
                tracing::info!("update helper started, closing");
                if let Some(quit) = &rt.quit {
                    quit();
                }
            }
            Err(e) => {
                tracing::warn!(error = ?e, "the update helper was not started");
                n.send(Msg::UpdateInstallFailed(e));
            }
        },
        Effect::UpdateReadyToast(version) => {
            let xml = crate::notify_toast::toast_xml_with_launch(
                &i18n::update_ready(&version),
                i18n::t(i18n::Key::UpdateVerified),
                "",
                None,
                crate::update::UPDATE_TOAST_LAUNCH,
            );
            if let Err(e) =
                crate::notify_toast::show_toast(&xml, Some(crate::update::UPDATE_TOAST_LAUNCH))
            {
                tracing::warn!(error = %e, "showing the update toast failed");
            }
        }
        Effect::OpenNotices => {
            let path = rt.exe_path.with_file_name("THIRD_PARTY_NOTICES.md");
            let started = path.is_file()
                && std::process::Command::new("explorer")
                    .arg(&path)
                    .spawn()
                    .is_ok();
            if !started {
                n.banner(BannerKind::Warning, i18n::t(i18n::Key::AboutNoticesFailed));
            }
        }
        Effect::BridgeEnable(id, on) => {
            if on {
                let root = rt.bridges_root.clone();
                if let Some(m) = discover(&root, &|b| b == id).into_iter().next() {
                    rt.start_bridge(state, m);
                } else {
                    n.banner(BannerKind::Warning, i18n::bridge_not_installed(&id));
                }
            } else if let Some(b) = rt.bridges.remove(&id) {
                b.cloud_task.abort();
                b.alarms_task.abort();
                rt.tiles.cloud.remove(&id);
                rt.handle.spawn(async move { b.sup.shutdown().await });
            }
        }
        Effect::BridgeLoginStart(id) => {
            let Some(p) = bridge(rt, &id, &n) else {
                return;
            };
            let maps = LoginMaps::of(rt);
            rt.handle.spawn(async move {
                let step = p.start_login().await;
                on_login_step(&maps, &id, step, &n);
            });
        }
        Effect::BridgeLoginSubmit(id, fields) => {
            let Some(p) = bridge(rt, &id, &n) else {
                return;
            };
            let Some(pending) = lock(&rt.logins).remove(&id) else {
                n.banner(BannerKind::Warning, i18n::login_expired());
                return;
            };
            let maps = LoginMaps::of(rt);
            rt.handle.spawn(async move {
                let step = p
                    .submit_login(&pending.login_id, fields, &pending.secret_fields)
                    .await;
                on_login_submitted(&maps, &id, pending, step, &n);
            });
        }
        Effect::BridgeLoginCancel(id) => {
            lock(&rt.login_steps).remove(&id);
            let Some(pending) = lock(&rt.logins).remove(&id) else {
                return;
            };
            if let Some(p) = rt.bridges.get(&id).map(|b| b.provider.clone()) {
                rt.handle.spawn(async move {
                    if p.login_cancel(&pending.login_id).await.is_err() {
                        tracing::debug!("cancelling a bridge login failed");
                    }
                });
            }
        }
        Effect::BridgeAccount(id, account, op) => {
            let Some(p) = bridge(rt, &id, &n) else {
                return;
            };
            rt.handle.spawn(async move {
                let r = match op {
                    AccountOp::Connect => p.account_connect(&account).await,
                    AccountOp::Disconnect => p.account_disconnect(&account).await,
                    AccountOp::Logout => p.account_logout(&account).await,
                };
                if let Err(e) = r {
                    n.banner(BannerKind::Error, i18n::account_action_failed(&e));
                }
            });
        }
        Effect::BridgeRetry(id) => match rt.bridges.get(&id) {
            Some(b) => b.sup.retry(),
            None => {
                let root = rt.bridges_root.clone();
                if let Some(m) = discover(&root, &|b| b == id).into_iter().next() {
                    rt.start_bridge(state, m);
                }
            }
        },
        Effect::PlaybackList {
            device,
            from_unix,
            to_unix,
            request_id,
        } => {
            maintenance::refresh_absent_card(rt, &device, n.clone());
            let Some((dev, _)) = playback_device_of(&device, &rt.tiles, &rt.bridges) else {
                n.send(Msg::PlaybackSegmentsLoaded {
                    request_id,
                    result: Err(PlaybackListError::Unsupported),
                });
                return;
            };
            let from = unix_to_system_time(from_unix);
            let to = unix_to_system_time(to_unix);
            rt.handle.spawn(async move {
                let res = async {
                    let d = dev.get().await?;
                    let pb = d.playback().ok_or_else(not_playback)?;
                    pb.list(from, to, PlaybackSource::Sd).await
                }
                .await;
                let cloud = dev
                    .cached()
                    .and_then(|d| d.capabilities().playback)
                    .is_some_and(|c| c.cloud);
                let result = match res {
                    Ok(segs) => Ok(segs
                        .into_iter()
                        .map(|s| (system_time_to_unix(s.from), system_time_to_unix(s.to)))
                        .filter(|(a, b)| a < b)
                        .collect()),
                    Err(Error::NotSupported { .. }) => Err(PlaybackListError::Unsupported),
                    Err(e) => Err(PlaybackListError::Message(i18n::playback_list_failed(&e))),
                };
                n.send(Msg::PlaybackSegmentsLoaded { request_id, result });
                if cloud {
                    list_cloud(&dev, from, to, request_id, &n).await;
                }
            });
        }
        Effect::DayEventsFetch {
            device,
            day_start_unix,
        } => {
            // One request for the day, no timer. Any failure (no events capability, offline,
            // rate limit) is `None`: the timeline keeps the in-app history, no popup.
            let dev = playback_device_of(&device, &rt.tiles, &rt.bridges).map(|(d, _)| d);
            let from = unix_to_system_time(day_start_unix);
            // The day ends at the next local midnight: a 23 h or 25 h day is not 86 400 s.
            let day_end_unix = crate::ui::playback::day_end_unix(day_start_unix);
            let to = unix_to_system_time(day_end_unix);
            rt.handle.spawn(async move {
                let events = async {
                    let d = dev?.get().await.ok()?;
                    let ev = d.events()?;
                    let list = ev
                        .range(from, to, crate::day_events::MAX_DAY_EVENTS as u32)
                        .await
                        .ok()?;
                    Some(
                        list.into_iter()
                            .map(|a| (system_time_to_unix(a.at), a.kind))
                            .collect::<Vec<_>>(),
                    )
                }
                .await;
                n.send(Msg::DayEventsLoaded {
                    device,
                    day_start_unix,
                    day_end_unix,
                    fetched_unix: unix_now(),
                    events,
                });
            });
        }
        Effect::PlaybackOpen {
            device,
            from_unix,
            to_unix,
        } => {
            open_playback(rt, state, device, from_unix, to_unix);
        }
        Effect::PlaybackStop => rt.tiles.stop_playback(),
        Effect::PlaybackSnapshot(dir) => {
            let Some(pb) = &rt.tiles.playback else {
                return;
            };
            let h = pb.handle.clone();
            let name = state.display_name(&pb.device);
            rt.handle.spawn(async move {
                n.send(crate::saved_folder::snapshot_done(
                    snapshot(&h, &name, &dir).await,
                ));
            });
        }
        Effect::ClipStart {
            seq,
            device,
            camera,
            from_unix,
            to_unix,
            dir,
        } => {
            let fail = |f| Msg::Clip(crate::clip::ClipMsg::Done(seq, Err(f)));
            if std::fs::create_dir_all(&dir).is_err() {
                n.send(fail(crate::clip::ClipFailure::Io));
                return;
            }
            let Some(handle) = open_playback(rt, state, device, from_unix, to_unix) else {
                n.send(fail(crate::clip::ClipFailure::NoVideo));
                return;
            };
            let limit = Duration::from_secs(u64::try_from(to_unix - from_unix).unwrap_or(0));
            rt.tiles.clip = Some(clip::ClipRun::new(
                seq,
                handle,
                dir,
                clip::clip_file_name(&camera, from_unix),
                limit,
                std::time::Instant::now(),
            ));
        }
        Effect::ClipCancel(seq) => {
            if let Some(mut run) = rt.tiles.clip.take_if(|r| r.seq == seq) {
                run.cancel();
            }
        }
        Effect::OpenFolder(dir) => {
            if let Err(e) = std::process::Command::new("explorer").arg(&dir).spawn() {
                tracing::warn!(kind = ?e.kind(), "could not open the folder");
            }
        }
        Effect::PlaybackRetry => {
            if let Some(pb) = &rt.tiles.playback {
                pb.handle.retry();
            }
        }
        Effect::SetVerificationCode(id, secret) => {
            for b in rt.bridges.values() {
                b.provider.add_redacted_secret(&secret);
            }
            let mut refs = vec![device_key_ref(&id)];
            let mut device_ids = vec![id.clone()];
            if let Some(serial) = rt.tiles.serial(&id) {
                for (_, dev) in rt.tiles.cloud.all() {
                    if dev.id() != &id
                        && dev
                            .info()
                            .serial
                            .as_deref()
                            .is_some_and(|s| serials_match(s, &serial))
                    {
                        refs.push(device_key_ref(dev.id()));
                        device_ids.push(dev.id().clone());
                    }
                }
            }
            let store = rt.store.clone();
            let bridge_providers: Vec<_> = rt
                .bridges
                .values()
                .map(|bridge| bridge.provider.clone())
                .collect();
            let live_handle = rt.tiles.handles.get(&id).cloned();
            let pb_handle = rt
                .tiles
                .playback
                .as_ref()
                .filter(|pb| pb.device == id)
                .map(|pb| pb.handle.clone());
            let secret_for_err = secret.clone();
            rt.handle.spawn(async move {
                let saved = tokio::task::spawn_blocking(move || {
                    for provider in &bridge_providers {
                        for id in &device_ids {
                            provider.track_device_key_ref(id).map_err(|error| {
                                tracing::warn!(error = %error, "could not index a camera verification code for sign-out");
                            })?;
                        }
                    }
                    for r in &refs {
                        store.set(r, &secret).map_err(|_| ())?;
                    }
                    Ok::<(), ()>(())
                })
                .await
                .unwrap_or(Err(()));
                match saved {
                    Ok(()) => {
                        n.banner(BannerKind::Success, i18n::verify_code_saved());
                        if let Some(h) = live_handle {
                            h.retry();
                        }
                        if let Some(h) = pb_handle {
                            h.retry();
                        }
                    }
                    _ => {
                        n.banner(BannerKind::Warning, i18n::verify_code_ephemeral());
                        n.send(Msg::EphemeralSecret(id, secret_for_err));
                        if let Some(h) = pb_handle {
                            h.retry();
                        }
                    }
                }
            });
        }
        Effect::ShowToast {
            camera_name,
            kind_label,
            time_label,
            picture_path,
            device_id,
            alarm_id,
        } => {
            let launch = toast_launch(&device_id, alarm_id.as_ref());
            let xml = crate::notify_toast::toast_xml_with_launch(
                &camera_name,
                &kind_label,
                &time_label,
                picture_path.as_deref(),
                &launch,
            );
            if let Err(e) = crate::notify_toast::show_toast(&xml, Some(&launch)) {
                tracing::warn!(error = %e, "showing OS toast failed");
            }
        }
        Effect::FetchToastPicture {
            device_id,
            alarm_id,
            camera_name,
            kind_label,
            time_label,
        } => {
            // Fetch the picture (independent of the viewer's own cache), decode it to a
            // toast-sized file under the app's cache dir, then show the toast. Picture
            // bytes and paths are never logged.
            let target_dev = rt.tiles.cloud.find(&device_id);
            let toast_cache_dir = rt.data_dir().toast_cache();
            rt.handle.spawn(async move {
                let picture_path = match target_dev {
                    Some(dev) => match dev.events() {
                        Some(ev) => match ev.picture(&alarm_id).await {
                            // Decoding and downscaling is CPU work: keep it off the
                            // async workers.
                            Ok(img) => {
                                let id = alarm_id.clone();
                                tokio::task::spawn_blocking(move || {
                                    crate::notify_toast::save_toast_image(
                                        &toast_cache_dir,
                                        id.as_str(),
                                        &img,
                                    )
                                })
                                .await
                                .ok()
                                .flatten()
                            }
                            Err(_) => None,
                        },
                        None => None,
                    },
                    None => None,
                };
                let launch = toast_launch(&device_id, Some(&alarm_id));
                let xml = crate::notify_toast::toast_xml_with_launch(
                    &camera_name,
                    &kind_label,
                    &time_label,
                    picture_path.as_deref(),
                    &launch,
                );
                if let Err(e) = crate::notify_toast::show_toast(&xml, Some(&launch)) {
                    tracing::warn!(error = %e, "showing OS toast failed");
                }
                // No Msg needed: the toast is shown as a side effect here.
                let _ = &n;
            });
        }
        Effect::ShowPreviewToast {
            device_id,
            alarm_id,
            preview,
            camera_name,
            kind_label,
            time_label,
        } => {
            // The frame stays on this machine: it is written as a small JPEG under the
            // toast cache and the toast points at that file. Paths are never logged.
            let toast_cache_dir = rt.data_dir().toast_cache();
            rt.handle.spawn(async move {
                let id = alarm_id.clone();
                let picture_path = tokio::task::spawn_blocking(move || {
                    crate::notify_toast::save_toast_preview(
                        &toast_cache_dir,
                        id.as_str(),
                        &preview.0,
                    )
                })
                .await
                .ok()
                .flatten();
                let launch = toast_launch(&device_id, Some(&alarm_id));
                let xml = crate::notify_toast::toast_xml_with_launch(
                    &camera_name,
                    &kind_label,
                    &time_label,
                    picture_path.as_deref(),
                    &launch,
                );
                if let Err(e) = crate::notify_toast::show_toast(&xml, Some(&launch)) {
                    tracing::warn!(error = %e, "showing OS toast failed");
                }
            });
        }
        Effect::StartupSummaryAfter(wait) => {
            let n = n.clone();
            rt.handle.spawn(async move {
                tokio::time::sleep(wait).await;
                n.send(Msg::StartupSummaryDue);
            });
        }
        Effect::FetchAlarmPicture(dev_id, alarm_id, index) => {
            // Find the device and call Events::picture
            let target_dev = rt.tiles.cloud.find(&dev_id);
            let n = n.clone();
            rt.handle.spawn(async move {
                let res = match target_dev {
                    Some(dev) => {
                        match dev.events() {
                            Some(ev) => match ev.picture(&alarm_id).await {
                                Ok(img) => Ok(img),
                                Err(e) => Err(crate::i18n::error_kind(&e).to_owned()),
                            },
                            None => Err(crate::i18n::t(crate::i18n::Key::ErrorEventsNotSupported)
                                .to_owned()),
                        }
                    }
                    None => Err(crate::i18n::t(crate::i18n::Key::ErrorDeviceNotFound).to_owned()),
                };
                n.send(Msg::AlarmPictureLoaded(dev_id, alarm_id, res, index));
            });
        }
        Effect::FetchAlarmThumb(dev_id, alarm_id) => {
            // List preview: fetch (and decrypt, in the bridge), then downscale off the UI and
            // async threads so only the small RGBA copy reaches the state.
            let target_dev = rt.tiles.cloud.find(&dev_id);
            let n = n.clone();
            rt.handle.spawn(async move {
                let fetched = match target_dev.as_ref().and_then(|d| d.events()) {
                    Some(ev) => ev.picture(&alarm_id).await,
                    None => Err(Error::Internal("no event source".into())),
                };
                let res = match fetched {
                    Ok(img) => {
                        let decoded = tokio::task::spawn_blocking(move || {
                            crate::picture_cache::decode_thumbnail(
                                &img,
                                crate::picture_cache::LIST_THUMB_MAX,
                            )
                        })
                        .await
                        .ok()
                        .flatten();
                        decoded.ok_or_else(|| {
                            tracing::warn!("alarm preview could not be decoded");
                            crate::state::ThumbFailure::Failed
                        })
                    }
                    Err(Error::Auth { .. }) => Err(crate::state::ThumbFailure::Locked),
                    Err(e) => {
                        // Kind only: the error text could carry request details. Warn level so a
                        // preview that never shows leaves a trace in the default log.
                        tracing::warn!(kind = crate::i18n::error_kind(&e), "alarm preview failed");
                        Err(crate::state::ThumbFailure::Failed)
                    }
                };
                n.send(Msg::AlarmThumbLoaded(dev_id, alarm_id, res));
            });
        }
        Effect::FetchPrevPicture(dev_id, alarm_id) => {
            // `alarms` is newest-first; the alarms with a picture for this device, in the
            // same order, are what the viewer's prev/next buttons page through. "Prev" (older)
            // means the next entry after the current one in that filtered list.
            let with_pics: Vec<&AlarmId> = state
                .notifications
                .alarms
                .iter()
                .filter(|a| a.device_id == dev_id && a.has_picture)
                .map(|a| &a.id)
                .collect();
            if let Some(idx) = with_pics.iter().position(|id| **id == alarm_id)
                && idx + 1 < with_pics.len()
            {
                n.send(Msg::FetchAlarmPicture(
                    dev_id,
                    with_pics[idx + 1].clone(),
                    Some(idx + 1),
                ));
            }
        }
        Effect::FetchNextPicture(dev_id, alarm_id) => {
            // "Next" (newer) means the previous entry in the filtered list.
            let with_pics: Vec<&AlarmId> = state
                .notifications
                .alarms
                .iter()
                .filter(|a| a.device_id == dev_id && a.has_picture)
                .map(|a| &a.id)
                .collect();
            if let Some(idx) = with_pics.iter().position(|id| **id == alarm_id)
                && idx > 0
            {
                n.send(Msg::FetchAlarmPicture(
                    dev_id,
                    with_pics[idx - 1].clone(),
                    Some(idx - 1),
                ));
            }
        }
        Effect::OpenPlaybackAt(dev_id, _alarm_id, alarm_unix) => {
            // Open playback directly at the alarm's day; no picture fetch is needed here.
            let (day, day_start_unix) = crate::ui::playback::day_of_time(
                std::time::SystemTime::UNIX_EPOCH
                    + std::time::Duration::from_secs(alarm_unix as u64),
            );
            n.send(Msg::OpenPlayback {
                device: dev_id,
                day,
                day_start_unix,
            });
            n.send(Msg::PlaybackAlarm(alarm_unix));
        }
        Effect::OpenEvent(dev_id, alarm_id) => {
            let has_playback = rt
                .tiles
                .capabilities(&dev_id)
                .and_then(|c| c.playback)
                .is_some();
            let msgs = state
                .notifications
                .alarms
                .iter()
                .find(|a| a.id == alarm_id && a.device_id == dev_id)
                .map(|a| crate::ui::notifications::toast_open_msgs(state, a, has_playback));
            match msgs {
                Some(msgs) => {
                    for m in msgs {
                        n.send(m);
                    }
                }
                None => n.send(Msg::ToastActivated(dev_id)),
            }
        }
        Effect::FocusCamera(dev_id) => {
            if let Some(act) = &rt.activate {
                act();
            }
            // Navigate page to camera if needed
            if let Some(target_page) = crate::ui::page_of(&state.layout, &dev_id)
                && target_page != state.page
            {
                for step in crate::ui::page_steps(state.page, target_page) {
                    n.send(step);
                }
            }
        }
    }
}

/// The launch string a toast carries: the event it is about, or the bare camera id.
fn toast_launch(device: &DeviceId, alarm: Option<&AlarmId>) -> String {
    match alarm {
        Some(a) => crate::notify_toast::event_launch(device.as_str(), a.as_str()),
        None => device.as_str().to_owned(),
    }
}

/// Resolves the device that serves playback for `id`, along with that target device's id.
fn playback_device_of(
    id: &DeviceId,
    tiles: &Tiles,
    bridges: &BTreeMap<String, BridgeRt>,
) -> Option<(Arc<TileDevice>, DeviceId)> {
    if let Some(dev) = tiles.devices.get(id)
        && dev.cached().is_some_and(|d| d.playback().is_some())
    {
        return Some((dev.clone(), id.clone()));
    }
    if let Some((bridge_id, _)) = id.bridge_parts() {
        if let Some(dev) = tiles.cloud.find(id) {
            return dev
                .playback()
                .is_some()
                .then(|| (TileDevice::ready(dev), id.clone()));
        }
        let b = bridges.get(bridge_id)?;
        return Some((TileDevice::lazy(id.clone(), b.provider.clone()), id.clone()));
    }
    let serial = tiles.serial(id)?;
    let cloud_id = match_cloud_playback_by_serial(&serial, &tiles.cloud.playback_candidates())?;
    let cloud_dev = tiles.cloud.find(&cloud_id)?;
    Some((TileDevice::ready(cloud_dev), cloud_id))
}

fn provider_channels_for(
    rt: &Runtime,
    target_id: &DeviceId,
) -> (
    watch::Receiver<ProviderHealth>,
    broadcast::Receiver<ProviderEvent>,
) {
    if let Some(b) = target_id
        .bridge_parts()
        .and_then(|(b_id, _)| rt.bridges.get(b_id))
    {
        return (b.health.clone(), b.provider.subscribe());
    }
    (rt.lan_health.subscribe(), rt.lan.subscribe())
}

/// Opens the playback tile on `device` for `[from_unix, to_unix]`, replacing any playback.
/// `None` when FFmpeg is missing or the device has no playback.
fn open_playback(
    rt: &mut Runtime,
    state: &AppState,
    device: DeviceId,
    from_unix: i64,
    to_unix: i64,
) -> Option<Arc<TileHandle>> {
    rt.tiles.stop_playback();
    if !rt.ffmpeg_ok {
        rt.tiles.playback_ffmpeg_missing = true;
        return None;
    }
    let (dev, target_id) = playback_device_of(&device, &rt.tiles, &rt.bridges)?;
    let (health, events) = provider_channels_for(rt, &target_id);
    let decode = state.settings.decode;
    let gpu = rt.ensure_gpu(decode, state.settings.decode_adapter.as_deref());
    let opener: Arc<dyn SourceOpener> = Arc::new(PlaybackOpener {
        dev,
        from: unix_to_system_time(from_unix),
        to: unix_to_system_time(to_unix),
        source: PlaybackSource::Sd,
    });
    let slot = Arc::new(FrameSlot::default());
    let _enter = rt.handle.enter();
    let handle = Arc::new(TileRunner::spawn(
        opener,
        rt.store.clone(),
        health,
        gpu,
        decode,
        rt.env_cpu,
        events,
        None,
        slot.clone(),
        rt.repaint.clone(),
    ));
    rt.tiles.playback = Some(PlaybackTile {
        device,
        handle: handle.clone(),
        slot,
    });
    Some(handle)
}

/// Lists the cloud recordings of the day and reports them as
/// [`Msg::PlaybackCloudLoaded`]; a failure shows as no cloud recordings.
async fn list_cloud(
    dev: &TileDevice,
    from: SystemTime,
    to: SystemTime,
    request_id: u64,
    n: &Notifier,
) {
    let res = async {
        let d = dev.get().await?;
        let pb = d.playback().ok_or_else(not_playback)?;
        pb.list(from, to, PlaybackSource::Cloud).await
    }
    .await;
    let segments = match res {
        Ok(segs) => segs
            .into_iter()
            .map(|s| (system_time_to_unix(s.from), system_time_to_unix(s.to)))
            .collect(),
        // The day still shows its SD recordings.
        Err(_) => {
            tracing::info!("cloud recordings unavailable");
            Vec::new()
        }
    };
    n.send(Msg::PlaybackCloudLoaded {
        request_id,
        segments,
    });
}

async fn snapshot(h: &TileHandle, name: &str, dir: &Path) -> Result<PathBuf, Error> {
    let d = dir.to_path_buf();
    // A failed join can only be a panic; the write below then reports the real error.
    if let Ok(Err(e)) = tokio::task::spawn_blocking(move || std::fs::create_dir_all(d)).await {
        return Err(Error::Io(e.kind().to_string()));
    }
    h.snapshot(name, dir).await
}

#[cfg(test)]
mod ptz_login_tests {
    use std::sync::mpsc;

    use std::collections::HashMap;
    use std::sync::Mutex;

    use camdeck_bridge::host::{FieldKind, LoginField, LoginStep};
    use camdeck_core::caps::{DeviceInfo, PtzCaps};
    use camdeck_core::ids::PresetId;
    use camdeck_core::traits::{BoxFuture, Ptz, PtzVelocity};

    use super::*;

    /// A PTZ camera that records the timeout of every continuous move.
    struct FakePtz {
        id: DeviceId,
        presets: bool,
        timeouts: Mutex<Vec<Duration>>,
        /// Every preset goto fails with a timeout.
        goto_fails: bool,
    }

    impl FakePtz {
        fn new(presets: bool) -> Arc<FakePtz> {
            Arc::new(FakePtz {
                id: DeviceId::new("lan:fake-ptz"),
                presets,
                timeouts: Mutex::new(Vec::new()),
                goto_fails: false,
            })
        }
    }

    fn test_notifier() -> (Notifier, mpsc::Receiver<Msg>) {
        let (tx, rx) = mpsc::channel();
        let n = Notifier {
            tx,
            repaint: Arc::new(|| {}),
        };
        (n, rx)
    }

    impl Device for FakePtz {
        fn id(&self) -> &DeviceId {
            &self.id
        }
        fn info(&self) -> DeviceInfo {
            DeviceInfo {
                name: "Fake".into(),
                manufacturer: None,
                model: None,
                firmware: None,
                serial: None,
                online: true,
                wifi_signal: None,
            }
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities {
                ptz: Some(PtzCaps {
                    continuous: true,
                    presets: self.presets,
                    ..PtzCaps::default()
                }),
                ..Capabilities::default()
            }
        }
        fn probe(&self) -> BoxFuture<'_, Result<Capabilities, Error>> {
            Box::pin(async move { Ok(self.capabilities()) })
        }
        fn ptz(&self) -> Option<&dyn Ptz> {
            Some(self)
        }
    }

    impl Ptz for FakePtz {
        fn continuous_move(
            &self,
            _v: PtzVelocity,
            timeout: Duration,
        ) -> BoxFuture<'_, Result<(), Error>> {
            lock(&self.timeouts).push(timeout);
            Box::pin(async { Ok(()) })
        }
        fn stop(&self) -> BoxFuture<'_, Result<(), Error>> {
            Box::pin(async { Ok(()) })
        }
        fn presets(&self) -> BoxFuture<'_, Result<Vec<Preset>, Error>> {
            Box::pin(async {
                Ok(vec![Preset {
                    id: PresetId::new("1"),
                    name: "Cổng".into(),
                    position: None,
                }])
            })
        }
        fn goto_preset<'a>(&'a self, _id: &'a PresetId) -> BoxFuture<'a, Result<(), Error>> {
            let fails = self.goto_fails;
            Box::pin(async move { if fails { Err(Error::Timeout) } else { Ok(()) } })
        }
    }

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(f)
    }

    #[test]
    fn ptz_timeout_is_one_second() {
        assert_eq!(PTZ_TIMEOUT, Duration::from_secs(1));
        let cam = FakePtz::new(false);
        let v = PtzVelocity {
            pan: 0.5,
            tilt: 0.0,
            zoom: 0.0,
        };
        let (n, _rx) = test_notifier();
        block_on(ptz(
            cam.id.clone(),
            TileDevice::ready(cam.clone()),
            crate::state::PtzCmd::Move(v),
            n,
            None,
            false,
        ));
        assert_eq!(*lock(&cam.timeouts), vec![Duration::from_secs(1)]);
    }

    /// Regression: a manual goto marks its preset reached when sent; a goto that fails must
    /// tell the state, also without a cloud fallback. It also reports the command, so the pad
    /// can show it failing and Retry can send it again (UX-04).
    #[test]
    fn a_failed_preset_goto_is_reported_to_the_state() {
        let goto = |fails: bool, recovering: bool| {
            let cam = Arc::new(FakePtz {
                id: DeviceId::new("lan:fake-ptz"),
                presets: true,
                timeouts: Mutex::new(Vec::new()),
                goto_fails: fails,
            });
            let (n, rx) = test_notifier();
            let p = PresetId::new("1");
            block_on(ptz(
                cam.id.clone(),
                TileDevice::ready(cam.clone()),
                crate::state::PtzCmd::Goto(p),
                n,
                None,
                recovering,
            ));
            rx.try_iter().collect::<Vec<_>>()
        };
        let failed = goto(true, false);
        assert!(
            matches!(failed.as_slice(), [Msg::PtzGotoFailed(d, p), Msg::PtzFailed(d2, crate::state::PtzCmd::Goto(p2), reason)]
                if d.as_str() == "lan:fake-ptz" && p.as_str() == "1"
                    && d2 == d && p2 == p
                    && *reason == crate::ptz_failure::PtzFailReason::Unreachable),
            "{failed:?}"
        );
        let worked = goto(false, true);
        assert!(
            matches!(worked.as_slice(), [Msg::PtzOk(d)] if d.as_str() == "lan:fake-ptz"),
            "a goto that worked while the camera was failing reports the recovery: {worked:?}"
        );
        let quiet = goto(false, false);
        assert!(
            quiet.is_empty(),
            "a command that worked while all was well posts nothing: {quiet:?}"
        );
    }

    #[test]
    fn a_rename_the_provider_cannot_store_tells_the_user_it_stays_in_peeper() {
        let cam = FakePtz::new(true);
        let (n, rx) = test_notifier();
        block_on(rename_preset_remote(
            cam.id.clone(),
            TileDevice::ready(cam),
            None,
            PresetId::new("1"),
            "Gate".into(),
            n,
        ));
        let msgs: Vec<Msg> = rx.try_iter().collect();
        assert!(
            matches!(msgs.as_slice(), [Msg::Banner(b)]
                if b.kind == BannerKind::Info && b.text == i18n::ptz_preset_rename_local_only()),
            "{msgs:?}"
        );
    }

    #[test]
    fn presets_fetched_only_with_capability() {
        let with = block_on(fetch_presets(TileDevice::ready(FakePtz::new(true))));
        assert_eq!(with.map(|l| l.len()), Some(1));
        let without = block_on(fetch_presets(TileDevice::ready(FakePtz::new(false))));
        assert!(without.is_none());
    }

    #[test]
    fn lan_tile_probes_until_ptz_is_detected() {
        let fresh = Capabilities::default();
        assert!(needs_probe(&fresh, false), "never probed");
        let probed = Capabilities {
            probed_at: Some(std::time::SystemTime::now()),
            ..Capabilities::default()
        };
        assert!(!needs_probe(&probed, false), "probed and PTZ step fine");
        assert!(
            needs_probe(&probed, true),
            "the PTZ part of the probe failed"
        );
    }

    fn user_input(login_id: &str) -> LoginStep {
        LoginStep::UserInput {
            login_id: login_id.into(),
            fields: vec![LoginField {
                name: "password".into(),
                label: "Mật khẩu".into(),
                kind: FieldKind::Secret,
                image: None,
            }],
            error: None,
        }
    }

    #[test]
    fn login_step_is_shared_with_the_dialog() {
        let maps = LoginMaps {
            pending: Arc::new(Mutex::new(HashMap::new())),
            steps: Arc::new(Mutex::new(HashMap::new())),
        };
        let (tx, rx) = mpsc::channel();
        let n = Notifier {
            tx,
            repaint: Arc::new(|| {}),
        };
        on_login_step(&maps, "fake", Ok(user_input("L1")), &n);
        assert!(matches!(
            lock(&maps.steps).get("fake"),
            Some(LoginStep::UserInput { login_id, .. }) if login_id == "L1"
        ));
        assert!(lock(&maps.pending).contains_key("fake"));

        let done = LoginStep::Complete {
            login_id: "L1".into(),
            account_id: "acc-1".into(),
            display_name: None,
            credentials: Default::default(),
        };
        on_login_step(&maps, "fake", Ok(done), &n);
        assert!(lock(&maps.steps).is_empty());
        assert!(lock(&maps.pending).is_empty());
        let msgs: Vec<Msg> = rx.try_iter().collect();
        assert!(msgs.iter().any(|m| matches!(m, Msg::CloseDialog)));
    }

    #[test]
    fn unreachable_cloud_keeps_the_submitted_step_open() {
        let maps = LoginMaps {
            pending: Arc::new(Mutex::new(HashMap::new())),
            steps: Arc::new(Mutex::new(HashMap::new())),
        };
        let (tx, rx) = mpsc::channel();
        let n = Notifier {
            tx,
            repaint: Arc::new(|| {}),
        };
        on_login_step(&maps, "fake", Ok(user_input("L1")), &n);
        // The dialog and the submit effect take both out when the user submits.
        let pending = lock(&maps.pending).remove("fake").unwrap();
        lock(&maps.steps).remove("fake");

        on_login_submitted(&maps, "fake", pending, Err(Error::Timeout), &n);
        assert!(matches!(
            lock(&maps.steps).get("fake"),
            Some(LoginStep::UserInput { login_id, .. }) if login_id == "L1"
        ));
        assert_eq!(lock(&maps.pending)["fake"].login_id, "L1");
        let msgs: Vec<Msg> = rx.try_iter().collect();
        assert!(!msgs.iter().any(|m| matches!(m, Msg::CloseDialog)));

        // Any other failure ends the sign-in.
        let pending = lock(&maps.pending).remove("fake").unwrap();
        lock(&maps.steps).remove("fake");
        on_login_submitted(
            &maps,
            "fake",
            pending,
            Err(Error::Auth { user_action: false }),
            &n,
        );
        assert!(lock(&maps.steps).is_empty());
        assert!(lock(&maps.pending).is_empty());
    }
}

#[cfg(test)]
mod startup_update_tests {
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use camdeck_config::model::{Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_config::store::ConfigStore;
    use camdeck_core::ids::CredentialRef;
    use camdeck_core::secret::{InMemorySecretStore, SecretStore, SecretString};
    use camdeck_lan::provider::LanProvider;

    use super::*;
    use crate::autostart::{self, MemoryRunKey, RunKey};
    use crate::update::{Http, HttpError};

    struct Fixture {
        _home: tempfile::TempDir,
        tokio: tokio::runtime::Runtime,
        rt: Runtime,
        state: AppState,
    }

    fn fixture() -> Fixture {
        let home = tempfile::tempdir().unwrap();
        let dir = DataDir::resolve(
            Some(home.path().join("data").into()),
            Path::new("E:\\unused"),
        );
        let tokio = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
        let lan = Arc::new(LanProvider::new(store.clone(), None));
        let state = AppState::new(&dir, &Config::default(), Layout::default());
        let rt = Runtime::new(
            tokio.handle().clone(),
            Arc::new(ConfigStore::new(dir)),
            store,
            lan,
            home.path().join("bridges"),
        );
        Fixture {
            _home: home,
            tokio,
            rt,
            state,
        }
    }

    /// Waits for the next message from background work.
    fn next_msg(f: &Fixture) -> Msg {
        let _ = &f.tokio;
        let mut msg = None;
        camdeck_core::test_support::wait_until(
            "no message",
            Duration::from_secs(10),
            Duration::from_millis(5),
            || {
                msg = f.rt.drain_msgs().into_iter().next();
                msg.is_some()
            },
        );
        msg.unwrap()
    }

    /// Runs `msg` through the real reducer and applies every effect it asks for.
    fn dispatch(f: &mut Fixture, msg: Msg) {
        for effect in crate::state::update(&mut f.state, msg) {
            apply(effect, &f.state, &mut f.rt);
        }
    }

    /// A browser that must never be asked to open anything.
    struct NoBrowser;
    impl crate::cloud::service::Browser for NoBrowser {
        fn open(&self, _: &str) -> std::io::Result<()> {
            panic!("local mode opened a browser");
        }
    }

    /// The real sync service and keys over the in-memory backend, with an empty secret store.
    /// Returns the backend so a test can read its request log.
    fn real_sync_over_mock(f: &mut Fixture) -> Arc<crate::cloud::mock::MockSupabase> {
        let mock = Arc::new(crate::cloud::mock::MockSupabase::new());
        let secrets: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
        real_sync_with(f, mock.clone(), secrets);
        mock
    }

    /// The real sync service and keys over `mock` and `secrets`.
    fn real_sync_with(
        f: &mut Fixture,
        mock: Arc<crate::cloud::mock::MockSupabase>,
        secrets: Arc<dyn SecretStore>,
    ) {
        use crate::cloud::{
            directory::SupabaseDirectory, service::SupabaseSync, session::Sessions,
        };
        use crate::sync_keys::{DirectoryKeys, SecretStoreKeys};

        let sessions = Arc::new(Sessions::new(mock.clone(), secrets.clone()));
        f.rt.sync = Arc::new(SupabaseSync::new(
            sessions.clone(),
            "https://project.example.test".into(),
            Box::new(NoBrowser),
        ));
        f.rt.sync_keys = Arc::new(DirectoryKeys::new(
            Arc::new(SupabaseDirectory::new(sessions)),
            Arc::new(SecretStoreKeys::new(secrets)),
            "test pc".into(),
            camdeck_sync::KdfParams::FLOOR,
        ));
    }

    /// A secret store that holds a session issued by `earlier` and some sync entries, as a PC
    /// that signed in on an earlier run. Pass a backend of its own to leave the one under test
    /// untouched.
    fn store_of_a_signed_in_pc(
        earlier: &Arc<crate::cloud::mock::MockSupabase>,
    ) -> Arc<dyn SecretStore> {
        use crate::cloud::{auth, session::Sessions};
        const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

        let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
        let sessions = Sessions::new(earlier.clone(), store.clone());
        let code = earlier.issue_code(VERIFIER);
        let tokens = auth::exchange(sessions.http(), &code, VERIFIER, sessions.now()).unwrap();
        sessions.begin(tokens).unwrap();
        for name in SYNC_ENTRIES {
            store
                .set(&CredentialRef::new(*name), &SecretString::from("00"))
                .unwrap();
        }
        store
    }

    /// Entries the key store keeps for the account, next to the session.
    const SYNC_ENTRIES: &[&str] = &[
        "camdeck-sync/sync/device-id",
        "camdeck-sync/sync/device-key",
        "camdeck-sync/sync/keyring",
        "camdeck-sync/sync/account-pin",
        "camdeck-sync/sync/pair-nonce",
        "camdeck-sync/sync/pair-approver",
        "camdeck-sync/sync/pair-confirmed",
    ];

    fn held(store: &Arc<dyn SecretStore>, name: &str) -> bool {
        store.get(&CredentialRef::new(name)).is_ok()
    }

    #[test]
    fn cloud_off_sends_no_backend_request_even_with_a_stored_session() {
        let mut f = fixture();
        let mock = Arc::new(crate::cloud::mock::MockSupabase::new());
        let earlier = Arc::new(crate::cloud::mock::MockSupabase::new());
        let secrets = store_of_a_signed_in_pc(&earlier);
        assert!(held(&secrets, crate::cloud::session::SESSION_REF));
        real_sync_with(&mut f, mock.clone(), secrets.clone());

        dispatch(&mut f, Msg::SetCloudOff(true));
        assert!(f.state.settings.cloud_off);

        // Start-up, a stray sign-in and every sync step: none reaches the backend.
        dispatch(&mut f, Msg::SyncStart);
        dispatch(&mut f, Msg::SyncSignIn);
        dispatch(&mut f, Msg::SyncNow);
        dispatch(&mut f, Msg::SyncRefreshDevices);
        let account = crate::sync_flow::Account {
            email: "a@b.c".into(),
        };
        // The effects themselves are guarded too, in case a state path ever asks for one.
        for effect in [
            Effect::SyncRestore,
            Effect::SyncSignIn,
            Effect::SyncCancelSignIn,
            Effect::SyncKeys(account.clone()),
            Effect::SyncKeyView(account.clone()),
            Effect::SyncMode(account.clone()),
            Effect::SyncKeyAction(
                account.clone(),
                crate::sync_flow::KeyAction::RegenerateRecovery,
            ),
            Effect::SyncRun(account),
            Effect::SyncSignOut { forget_data: false },
        ] {
            apply(effect, &f.state, &mut f.rt);
        }
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(mock.log(), Vec::<String>::new(), "cloud off is silent");
        assert_eq!(mock.refreshes(), 0);
        assert_eq!(mock.logouts(), 0);
        assert!(f.state.sync.account.is_none());
        assert!(
            held(&secrets, crate::cloud::session::SESSION_REF),
            "the stored session is left alone, not read"
        );
    }

    #[test]
    fn turning_cloud_off_back_on_restores_the_stored_session() {
        let mut f = fixture();
        let mock = Arc::new(crate::cloud::mock::MockSupabase::new());
        let secrets = store_of_a_signed_in_pc(&mock);
        real_sync_with(&mut f, mock.clone(), secrets);
        dispatch(&mut f, Msg::SetCloudOff(true));
        dispatch(&mut f, Msg::SetCloudOff(false));
        match next_msg(&f) {
            Msg::SyncRestored {
                available: true,
                account: Some(a),
            } => assert_eq!(a.email, crate::cloud::mock::MockSupabase::EMAIL),
            other => panic!("unexpected {other:?}"),
        }
        assert!(
            mock.refreshes() >= 1,
            "the stored session is renewed once sync is on"
        );
    }

    #[test]
    fn sign_out_with_forget_deletes_every_sync_entry_and_the_session() {
        let mut f = fixture();
        let mock = Arc::new(crate::cloud::mock::MockSupabase::new());
        let secrets = store_of_a_signed_in_pc(&mock);
        real_sync_with(&mut f, mock.clone(), secrets.clone());
        // Signed in, as after a restore, without the key and sync steps that would follow.
        f.state.sync.restored(
            true,
            Some(crate::sync_flow::Account {
                email: "a@b.c".into(),
            }),
        );

        assert!(f.rt.sync.session().is_some(), "the stored session restores");

        dispatch(&mut f, Msg::SyncSignOut { forget_data: true });
        camdeck_core::test_support::wait_until(
            "forgotten",
            Duration::from_secs(10),
            Duration::from_millis(5),
            || {
                !held(&secrets, crate::cloud::session::SESSION_REF)
                    && !held(&secrets, SYNC_ENTRIES[0])
            },
        );
        assert!(SYNC_ENTRIES.iter().all(|n| !held(&secrets, n)));
        assert_eq!(mock.logouts(), 1, "the existing best-effort logout");
        assert!(f.state.sync.account.is_none());
    }

    #[test]
    fn forget_sync_data_works_signed_out_and_with_cloud_off_and_sends_nothing() {
        for cloud_off in [false, true] {
            let mut f = fixture();
            let mock = Arc::new(crate::cloud::mock::MockSupabase::new());
            let earlier = Arc::new(crate::cloud::mock::MockSupabase::new());
            let secrets = store_of_a_signed_in_pc(&earlier);
            real_sync_with(&mut f, mock.clone(), secrets.clone());
            f.state.settings.cloud_off = cloud_off;
            assert!(f.state.sync.account.is_none(), "signed out");
            assert!(SYNC_ENTRIES.iter().any(|n| held(&secrets, n)));

            dispatch(&mut f, Msg::SyncSignOut { forget_data: true });
            camdeck_core::test_support::wait_until(
                "forgotten",
                Duration::from_secs(10),
                Duration::from_millis(5),
                || SYNC_ENTRIES.iter().all(|n| !held(&secrets, n)),
            );
            assert_eq!(
                mock.log(),
                Vec::<String>::new(),
                "no request (cloud_off={cloud_off})"
            );
            assert_eq!(mock.refreshes(), 0);
            assert_eq!(mock.logouts(), 0);
        }
    }

    #[test]
    fn plain_sign_out_keeps_the_device_id_and_secret() {
        let mut f = fixture();
        let mock = Arc::new(crate::cloud::mock::MockSupabase::new());
        let secrets = store_of_a_signed_in_pc(&mock);
        real_sync_with(&mut f, mock.clone(), secrets.clone());
        f.state.sync.restored(
            true,
            Some(crate::sync_flow::Account {
                email: "a@b.c".into(),
            }),
        );

        dispatch(&mut f, Msg::SyncSignOut { forget_data: false });
        camdeck_core::test_support::wait_until(
            "signed out",
            Duration::from_secs(10),
            Duration::from_millis(5),
            || {
                !held(&secrets, crate::cloud::session::SESSION_REF)
                    && !held(&secrets, "camdeck-sync/sync/keyring")
            },
        );
        assert!(held(&secrets, "camdeck-sync/sync/device-id"));
        assert!(held(&secrets, "camdeck-sync/sync/device-key"));
        assert!(held(&secrets, "camdeck-sync/sync/account-pin"));
    }

    #[test]
    fn local_mode_sends_no_backend_request() {
        let mut f = fixture();
        let mock = real_sync_over_mock(&mut f);

        // Start-up: the app asks the service who is signed in. With nothing stored, no request.
        dispatch(&mut f, Msg::SyncStart);
        let restored = next_msg(&f);
        assert!(matches!(
            restored,
            Msg::SyncRestored {
                available: true,
                account: None
            }
        ));
        dispatch(&mut f, restored);
        assert!(f.state.sync.account.is_none());

        // A settings change is saved, and the idle timers tick.
        dispatch(&mut f, Msg::SetEco(true));
        apply(Effect::SaveConfig, &f.state, &mut f.rt);
        dispatch(&mut f, Msg::AutoUpdateTick(1_000_000));
        // Sync buttons that are not on screen while signed out do nothing if a stray message
        // arrives.
        dispatch(&mut f, Msg::SyncNow);
        dispatch(&mut f, Msg::SyncRefreshDevices);

        // Let any background work finish, then look at what the backend saw.
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(mock.log(), Vec::<String>::new(), "local mode is silent");
    }

    /// A decoder change restarts the tile but keeps the password typed for this session
    /// (QC blocker: `start_tile` stops the tile again, which cleared it). The camera is at a
    /// documentation-only address, so nothing real is contacted.
    #[test]
    fn a_decoder_restart_keeps_the_session_password() {
        use secrecy::ExposeSecret as _;
        let mut f = fixture();
        let id = DeviceId::lan("cam-restart");
        let cam = camdeck_config::model::CameraConfig::new(
            id.clone(),
            "Porch",
            camdeck_core::ids::ProviderId::lan(),
            camdeck_core::ids::PresetKey::new("generic"),
            "192.0.2.10",
        );
        let cfg = Config {
            camera: vec![cam],
            ..Config::default()
        };
        let dir = DataDir::resolve(
            Some(f._home.path().join("data2").into()),
            Path::new("E:/unused"),
        );
        f.state = AppState::new(&dir, &cfg, Layout::default());
        f.rt.ffmpeg_ok = true;
        f.rt.sync_lan(&f.state);
        f.rt.start_all(&f.state);
        assert!(f.rt.tiles.handles.contains_key(&id), "the tile started");
        f.rt.tiles
            .ephemeral
            .insert(id.clone(), SecretString::from("FAKE-PASS-1"));
        let before = f.rt.tiles.handles.get(&id).cloned().unwrap();

        f.rt.restart_tiles(&f.state);

        let after = f.rt.tiles.handles.get(&id).cloned().expect("restarted");
        assert!(!Arc::ptr_eq(&before, &after), "a new pipeline was opened");
        let kept =
            f.rt.tiles
                .ephemeral
                .get(&id)
                .expect("the password survived the restart");
        assert_eq!(
            kept.expose_secret(),
            "FAKE-PASS-1",
            "the same password was kept"
        );

        // A real stop after the restart still forgets it.
        apply(Effect::StopTile(id.clone()), &f.state, &mut f.rt);
        assert!(!f.rt.tiles.handles.contains_key(&id), "the tile stopped");
        assert!(
            !f.rt.tiles.ephemeral.contains_key(&id),
            "stopping the tile deleted the session password"
        );
        f.rt.shutdown();
    }

    /// A tile that does not start does not keep the password handed to it: nothing would
    /// clear it later, since the tile has no pipeline to stop.
    #[test]
    fn a_failed_start_drops_the_session_password() {
        let mut f = fixture();
        let unknown = DeviceId::lan("cam-gone");
        start_tile_keeping(
            &f.state,
            &mut f.rt,
            unknown.clone(),
            Some(SecretString::from("FAKE-PASS-2")),
        );
        assert!(!f.rt.tiles.handles.contains_key(&unknown));
        assert!(
            !f.rt.tiles.ephemeral.contains_key(&unknown),
            "an unknown camera keeps no password"
        );

        let id = DeviceId::lan("cam-no-ffmpeg");
        let cam = camdeck_config::model::CameraConfig::new(
            id.clone(),
            "Gate",
            camdeck_core::ids::ProviderId::lan(),
            camdeck_core::ids::PresetKey::new("generic"),
            "192.0.2.11",
        );
        let cfg = Config {
            camera: vec![cam],
            ..Config::default()
        };
        let dir = DataDir::resolve(
            Some(f._home.path().join("data3").into()),
            Path::new("E:/unused"),
        );
        f.state = AppState::new(&dir, &cfg, Layout::default());
        f.rt.ffmpeg_ok = false;
        start_tile_keeping(
            &f.state,
            &mut f.rt,
            id.clone(),
            Some(SecretString::from("FAKE-PASS-3")),
        );
        assert!(!f.rt.tiles.handles.contains_key(&id));
        assert!(
            !f.rt.tiles.ephemeral.contains_key(&id),
            "a tile without FFmpeg keeps no password"
        );
        f.rt.shutdown();
    }

    #[test]
    fn the_startup_setting_writes_and_removes_the_run_value() {
        let mut f = fixture();
        let key = Arc::new(MemoryRunKey::default());
        f.rt.run_key = key.clone();
        f.rt.exe_path = PathBuf::from(r"E:\Apps\Peeper\peeper.exe");

        apply(Effect::SetRunOnStartup(true), &f.state, &mut f.rt);
        assert!(matches!(next_msg(&f), Msg::RunOnStartupIs(true)));
        assert_eq!(
            key.get(autostart::VALUE_NAME).unwrap().as_deref(),
            Some(r#""E:\Apps\Peeper\peeper.exe""#)
        );
        apply(Effect::ReadRunOnStartup, &f.state, &mut f.rt);
        assert!(matches!(next_msg(&f), Msg::RunOnStartupIs(true)));

        apply(Effect::SetRunOnStartup(false), &f.state, &mut f.rt);
        assert!(matches!(next_msg(&f), Msg::RunOnStartupIs(false)));
        assert_eq!(key.get(autostart::VALUE_NAME).unwrap(), None);

        // With start_minimized enabled, the Run value carries `--minimized`.
        f.state.settings.start_minimized = true;
        apply(Effect::SetRunOnStartup(true), &f.state, &mut f.rt);
        assert!(matches!(next_msg(&f), Msg::RunOnStartupIs(true)));
        assert_eq!(
            key.get(autostart::VALUE_NAME).unwrap().as_deref(),
            Some(r#""E:\Apps\Peeper\peeper.exe" --minimized"#)
        );
    }

    #[test]
    fn a_failing_registry_shows_a_banner_and_the_real_state() {
        let mut f = fixture();
        let key = Arc::new(MemoryRunKey::default());
        key.set_failing(true);
        f.rt.run_key = key;
        apply(Effect::SetRunOnStartup(true), &f.state, &mut f.rt);
        let msgs = f.rt.drain_msgs();
        assert!(msgs.iter().any(|m| matches!(m, Msg::Banner(_))));
        assert!(msgs.iter().any(|m| matches!(m, Msg::RunOnStartupIs(false))));
    }

    struct Offline;
    impl Http for Offline {
        fn get(
            &self,
            _: &str,
            _: u64,
            _: u64,
            _: &mut dyn FnMut(&[u8]) -> std::io::Result<()>,
        ) -> Result<u16, HttpError> {
            Err(HttpError::Offline)
        }
    }

    #[test]
    fn the_default_runtime_has_the_disabled_sync_service() {
        let mut f = fixture();
        apply(Effect::SyncRestore, &f.state, &mut f.rt);
        match next_msg(&f) {
            Msg::SyncRestored {
                available: false,
                account: None,
            } => {}
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn the_default_runtime_has_no_sync_keys() {
        let mut f = fixture();
        let account = crate::sync_flow::Account {
            email: "a@b.c".into(),
        };
        apply(Effect::SyncKeys(account.clone()), &f.state, &mut f.rt);
        assert!(matches!(
            next_msg(&f),
            Msg::SyncKeysReady(Err(crate::sync_flow::SyncError::Unavailable))
        ));
        apply(Effect::SyncKeyView(account.clone()), &f.state, &mut f.rt);
        assert!(matches!(next_msg(&f), Msg::SyncKeyView(Err(_))));
        apply(
            Effect::SyncKeyAction(account, crate::sync_flow::KeyAction::RegenerateRecovery),
            &f.state,
            &mut f.rt,
        );
        assert!(matches!(next_msg(&f), Msg::SyncKeyDone(Err(_))));
    }

    #[test]
    fn a_sign_in_effect_runs_the_service_and_answers_with_the_account_and_preview() {
        use crate::sync_flow::{FakeSyncService, Preview};
        let mut f = fixture();
        let fake = Arc::new(FakeSyncService::new("a@b.c"));
        f.rt.sync = fake.clone();
        apply(Effect::SyncSignIn, &f.state, &mut f.rt);
        match next_msg(&f) {
            Msg::SyncSignedIn(Ok((account, preview))) => {
                assert_eq!(account.email, "a@b.c");
                assert_eq!(
                    preview,
                    Preview {
                        cameras: 2,
                        accounts: 1,
                        preferences: 6
                    }
                );
            }
            other => panic!("unexpected {other:?}"),
        }
        apply(
            Effect::SyncRun(crate::sync_flow::Account {
                email: "a@b.c".into(),
            }),
            &f.state,
            &mut f.rt,
        );
        // Phase one answers with the pull; the fixture has no record backend.
        assert!(matches!(
            next_msg(&f),
            Msg::SyncPulled(Err(crate::sync_flow::SyncError::Unavailable))
        ));
        apply(Effect::SyncPushRecords, &f.state, &mut f.rt);
        assert!(matches!(next_msg(&f), Msg::SyncFinished(Err(_))));
        apply(
            Effect::SyncSignOut { forget_data: false },
            &f.state,
            &mut f.rt,
        );
        camdeck_core::test_support::wait_until(
            "sign out",
            Duration::from_secs(10),
            Duration::from_millis(5),
            || fake.calls().contains(&"sign_out"),
        );
    }

    #[test]
    fn an_offline_check_comes_back_as_an_error_message() {
        let mut f = fixture();
        f.rt.http = Arc::new(Offline);
        apply(Effect::CheckUpdate(true), &f.state, &mut f.rt);
        match next_msg(&f) {
            Msg::UpdateChecked {
                manual: true,
                result: Err(crate::update::UpdateError::Offline),
                ..
            } => {}
            other => panic!("unexpected {other:?}"),
        }
    }

    /// A verified MSI written to a temp folder.
    fn msi_on_disk(dir: &std::path::Path, bytes: &[u8]) -> crate::update::VerifiedMsi {
        use sha2::Digest as _;
        let path = dir.join("Peeper-9.9.9-x64.msi");
        std::fs::write(&path, bytes).unwrap();
        crate::update::VerifiedMsi {
            path,
            size: bytes.len() as u64,
            sha256: hex::encode(sha2::Sha256::digest(bytes)),
        }
    }

    /// An [`MsiApi`](crate::update::install::MsiApi) that names every package `name` and has
    /// Peeper registered in `registered`.
    struct FakeMsi {
        name: &'static str,
        registered: Option<PathBuf>,
    }

    impl crate::update::install::MsiApi for FakeMsi {
        fn identity(&self, _msi: &Path) -> Result<crate::update::install::MsiIdentity, String> {
            Ok(crate::update::install::MsiIdentity {
                upgrade_code: crate::update::install::UPGRADE_CODE.into(),
                product_name: self.name.into(),
            })
        }

        fn registered_folder(&self) -> Option<PathBuf> {
            self.registered.clone()
        }
    }

    fn peeper_msi(registered: Option<&str>) -> Arc<FakeMsi> {
        Arc::new(FakeMsi {
            name: crate::update::install::PRODUCT_NAME,
            registered: registered.map(PathBuf::from),
        })
    }

    fn counting_helper(f: &mut Fixture) -> Arc<AtomicUsize> {
        let launched = Arc::new(AtomicUsize::new(0));
        let l = launched.clone();
        f.rt.start_helper = Arc::new(move |_| {
            l.fetch_add(1, Ordering::SeqCst);
            Ok(())
        });
        launched
    }

    #[test]
    fn the_helper_gets_the_plan_and_then_the_window_closes() {
        let mut f = fixture();
        let dir = tempfile::tempdir().unwrap();
        let plans = Arc::new(std::sync::Mutex::new(Vec::new()));
        let quit = Arc::new(AtomicBool::new(false));
        let p = plans.clone();
        f.rt.start_helper = Arc::new(move |plan| {
            p.lock().unwrap().push(plan.clone());
            Ok(())
        });
        f.rt.msi = peeper_msi(Some(r"C:\Elsewhere\Peeper"));
        f.rt.exe_path = PathBuf::from(r"D:\Apps\Peeper\peeper.exe");
        let q = quit.clone();
        f.rt.quit = Some(Box::new(move || q.store(true, Ordering::SeqCst)));
        let msi = msi_on_disk(dir.path(), b"msi");
        apply(Effect::InstallUpdate(msi.clone()), &f.state, &mut f.rt);

        let plans = plans.lock().unwrap();
        assert_eq!(plans.len(), 1);
        let plan = &plans[0];
        assert_eq!(plan.msi, msi.path);
        assert_eq!(
            plan.sig,
            msi.path.with_file_name(format!(
                "{}.minisig",
                msi.path.file_name().unwrap().to_string_lossy()
            ))
        );
        // The folder of the running exe wins over the registered one.
        assert_eq!(plan.folder, PathBuf::from(r"D:\Apps\Peeper"));
        assert_eq!(plan.wait_pid, std::process::id());
        assert_eq!(plan.version.to_string(), "9.9.9");
        assert!(plan.log.ends_with("update-9.9.9.log"));
        assert!(plan.report.ends_with(r"updates\install-result.txt"));
        assert!(quit.load(Ordering::SeqCst));
    }

    #[test]
    fn a_changed_installer_is_deleted_and_never_started() {
        let mut f = fixture();
        let dir = tempfile::tempdir().unwrap();
        let launched = counting_helper(&mut f);
        f.rt.msi = peeper_msi(None);
        let msi = msi_on_disk(dir.path(), b"msi");
        std::fs::write(&msi.path, b"MSI").unwrap();
        apply(Effect::InstallUpdate(msi.clone()), &f.state, &mut f.rt);
        assert_eq!(launched.load(Ordering::SeqCst), 0);
        assert!(!msi.path.exists());
        assert!(matches!(
            next_msg(&f),
            Msg::UpdateInstallFailed(crate::update::UpdateError::HashMismatch)
        ));
    }

    #[test]
    fn another_product_is_never_installed() {
        let mut f = fixture();
        let dir = tempfile::tempdir().unwrap();
        let launched = counting_helper(&mut f);
        f.rt.msi = Arc::new(FakeMsi {
            name: "Other",
            registered: None,
        });
        apply(
            Effect::InstallUpdate(msi_on_disk(dir.path(), b"msi")),
            &f.state,
            &mut f.rt,
        );
        assert_eq!(launched.load(Ordering::SeqCst), 0);
        assert!(matches!(
            next_msg(&f),
            Msg::UpdateInstallFailed(crate::update::UpdateError::WrongPackage)
        ));
    }

    #[test]
    fn a_helper_that_does_not_start_keeps_the_window_open_and_reports() {
        let mut f = fixture();
        let quit = Arc::new(AtomicBool::new(false));
        let q = quit.clone();
        f.rt.quit = Some(Box::new(move || q.store(true, Ordering::SeqCst)));
        f.rt.msi = peeper_msi(None);
        // The default starter refuses.
        let dir = tempfile::tempdir().unwrap();
        apply(
            Effect::InstallUpdate(msi_on_disk(dir.path(), b"msi")),
            &f.state,
            &mut f.rt,
        );
        assert!(!quit.load(Ordering::SeqCst));
        assert!(matches!(next_msg(&f), Msg::UpdateInstallFailed(_)));
    }

    fn release(body: &[u8]) -> crate::update::Release {
        let asset = |name: &str, size: u64| crate::update::Asset {
            name: name.into(),
            url: format!("https://example.invalid/{name}"),
            size,
        };
        crate::update::Release {
            version: crate::update::Version::parse("9.9.9").unwrap().0,
            notes: String::new(),
            page_url: String::new(),
            msi: asset("Peeper-9.9.9-x64.msi", body.len() as u64),
            sha256: asset("Peeper-9.9.9-x64.msi.sha256", 0),
        }
    }

    /// Serves the MSI, its `.sha256` and a `.minisig` made with the TEST-ONLY `key`.
    fn served(
        r: &crate::update::Release,
        body: &[u8],
        key: &crate::update::release_key::test_keys::TestKey,
    ) -> crate::update::fake::FakeHttp {
        use sha2::Digest as _;
        let sha = hex::encode(sha2::Sha256::digest(body));
        crate::update::fake::FakeHttp::default()
            .on(&r.msi.url, 200, body)
            .on(&r.sha256.url, 200, sha.as_bytes())
            .on(
                &format!("{}.minisig", r.msi.url),
                200,
                key.sign(body, &r.msi.name).as_bytes(),
            )
    }

    #[test]
    fn a_download_reports_progress_and_checks_the_package() {
        let body = vec![7u8; 1000];
        let r = release(&body);
        let dir = tempfile::tempdir().unwrap();
        let sent = std::sync::Mutex::new(Vec::new());
        let key = crate::update::release_key::test_keys::TestKey::new();
        let got = download_update(
            &served(&r, &body, &key),
            &*peeper_msi(None),
            &r,
            dir.path(),
            &key.public(),
            &|m| sent.lock().unwrap().push(m),
            &|_| {},
        )
        .unwrap();
        assert!(got.path.ends_with("Peeper-9.9.9-x64.msi"));
        let sent = sent.into_inner().unwrap();
        // About one message per percent, ending with the full size.
        assert!(!sent.is_empty() && sent.len() <= 101, "{}", sent.len());
        assert!(matches!(sent.last(), Some(Msg::UpdateProgress(1000))));
    }

    #[test]
    fn a_downloaded_package_of_another_product_is_deleted() {
        let body = vec![7u8; 100];
        let r = release(&body);
        let dir = tempfile::tempdir().unwrap();
        let other = FakeMsi {
            name: "Other",
            registered: None,
        };
        let key = crate::update::release_key::test_keys::TestKey::new();
        let got = download_update(
            &served(&r, &body, &key),
            &other,
            &r,
            dir.path(),
            &key.public(),
            &|_| {},
            &|_| {},
        );
        assert_eq!(got, Err(crate::update::UpdateError::WrongPackage));
        assert!(!dir.path().join("Peeper-9.9.9-x64.msi").exists());
    }

    #[test]
    fn the_check_reports_a_metered_connection() {
        let mut f = fixture();
        f.rt.http = Arc::new(Offline);
        f.rt.metered = Arc::new(|| true);
        apply(Effect::CheckUpdate(false), &f.state, &mut f.rt);
        assert!(matches!(
            next_msg(&f),
            Msg::UpdateChecked {
                manual: false,
                metered: true,
                ..
            }
        ));
    }
}

#[cfg(test)]
mod preset_schedule_tests {
    use std::path::Path;
    use std::sync::Mutex;

    use camdeck_config::model::{
        CameraConfig, CameraPresetSchedule, Config, Layout, PresetScheduleEntry, ScheduleTime,
        Weekday,
    };
    use camdeck_config::paths::DataDir;
    use camdeck_config::store::ConfigStore;
    use camdeck_core::caps::{Capabilities, DeviceInfo, PtzCaps};
    use camdeck_core::ids::{PresetId, PresetKey, ProviderId};
    use camdeck_core::secret::{InMemorySecretStore, SecretStore};
    use camdeck_core::traits::{BoxFuture, Device, Preset, Ptz, PtzVelocity};
    use camdeck_lan::provider::LanProvider;
    use time::macros::datetime;
    use wiremock::matchers::{body_string_contains, method};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::preset_schedule::{Clock, FakeClock};
    use crate::state::update;

    struct RecordingPtz {
        id: DeviceId,
        presets_cap: bool,
        fail_with: Option<Error>,
        calls: Mutex<Vec<PresetId>>,
    }

    impl RecordingPtz {
        fn new(id: DeviceId, presets_cap: bool, fail_with: Option<Error>) -> Arc<Self> {
            Arc::new(RecordingPtz {
                id,
                presets_cap,
                fail_with,
                calls: Mutex::new(Vec::new()),
            })
        }
    }

    impl Device for RecordingPtz {
        fn id(&self) -> &DeviceId {
            &self.id
        }
        fn info(&self) -> DeviceInfo {
            DeviceInfo {
                name: "Fake PTZ".into(),
                manufacturer: None,
                model: None,
                firmware: None,
                serial: None,
                online: true,
                wifi_signal: None,
            }
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities {
                ptz: Some(PtzCaps {
                    continuous: true,
                    presets: self.presets_cap,
                    ..PtzCaps::default()
                }),
                ..Capabilities::default()
            }
        }
        fn probe(&self) -> BoxFuture<'_, Result<Capabilities, Error>> {
            Box::pin(async move { Ok(self.capabilities()) })
        }
        fn ptz(&self) -> Option<&dyn Ptz> {
            self.presets_cap.then_some(self as &dyn Ptz)
        }
    }

    impl Ptz for RecordingPtz {
        fn continuous_move(
            &self,
            _v: PtzVelocity,
            _timeout: Duration,
        ) -> BoxFuture<'_, Result<(), Error>> {
            Box::pin(async { Ok(()) })
        }
        fn stop(&self) -> BoxFuture<'_, Result<(), Error>> {
            Box::pin(async { Ok(()) })
        }
        fn presets(&self) -> BoxFuture<'_, Result<Vec<Preset>, Error>> {
            Box::pin(async {
                Ok(vec![
                    Preset {
                        id: PresetId::new("1"),
                        name: "Gate".into(),
                        position: None,
                    },
                    Preset {
                        id: PresetId::new("3"),
                        name: "Yard".into(),
                        position: None,
                    },
                ])
            })
        }
        fn goto_preset<'a>(&'a self, id: &'a PresetId) -> BoxFuture<'a, Result<(), Error>> {
            lock(&self.calls).push(id.clone());
            let fail = self.fail_with.clone();
            Box::pin(async move {
                match fail {
                    Some(e) => Err(e),
                    None => Ok(()),
                }
            })
        }
    }

    fn test_env(
        id: &DeviceId,
        port: u16,
        entries: Vec<PresetScheduleEntry>,
    ) -> (
        tempfile::TempDir,
        tokio::runtime::Runtime,
        AppState,
        Runtime,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::resolve(Some(dir.path().into()), Path::new("E:\\unused"));
        let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
        let lan = Arc::new(LanProvider::new(store.clone(), None));
        let tokio = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let rt = Runtime::new(
            tokio.handle().clone(),
            Arc::new(ConfigStore::new(data.clone())),
            store,
            lan,
            dir.path().join("bridges"),
        );
        let mut cfg = Config::default();
        let mut cam = CameraConfig::new(
            id.clone(),
            "Front Gate",
            ProviderId::lan(),
            PresetKey::new("ezviz-h8c"),
            "127.0.0.1",
        );
        cam.onvif_port = port;
        cfg.camera.push(cam);
        cfg.preset_schedules.insert(
            id.as_str().to_owned(),
            CameraPresetSchedule {
                enabled: true,
                entries,
            },
        );
        let state = AppState::new(&data, &cfg, Layout::default());
        (dir, tokio, state, rt)
    }

    fn wait_until(cond: impl Fn() -> bool) {
        camdeck_core::test_support::wait_until(
            "condition",
            Duration::from_secs(5),
            Duration::from_millis(10),
            cond,
        );
    }

    fn wait_for_msg(rt: &Runtime) -> Msg {
        let mut msg = None;
        camdeck_core::test_support::wait_until(
            "runtime msg",
            Duration::from_secs(5),
            Duration::from_millis(10),
            || {
                msg = rt.drain_msgs().into_iter().next();
                msg.is_some()
            },
        );
        msg.unwrap()
    }

    #[test]
    fn scheduled_preset_calls_goto_preset_on_fake_provider_with_right_id() {
        let id = DeviceId::lan("fake-sched-1");
        let entries = vec![
            PresetScheduleEntry {
                time: ScheduleTime::new(7, 0).unwrap(),
                days: Weekday::ALL.to_vec(),
                preset: 1,
                enabled: true,
            },
            PresetScheduleEntry {
                time: ScheduleTime::new(17, 0).unwrap(),
                days: Weekday::ALL.to_vec(),
                preset: 3,
                enabled: true,
            },
        ];
        let (_dir, _tokio, mut state, mut rt) = test_env(&id, 80, entries);
        let dev = RecordingPtz::new(id.clone(), true, None);
        rt.tiles
            .devices
            .insert(id.clone(), TileDevice::ready(dev.clone()));
        state.presets.insert(
            id.clone(),
            vec![
                Preset {
                    id: PresetId::new("1"),
                    name: "Gate".into(),
                    position: None,
                },
                Preset {
                    id: PresetId::new("3"),
                    name: "Yard".into(),
                    position: None,
                },
            ],
        );

        let clock = FakeClock::new(datetime!(2026-12-04 06:59:55 +07:00));
        // Anchor tick: no retroactive move.
        for fx in update(
            &mut state,
            Msg::PresetScheduleTick(clock.now_local().unwrap()),
        ) {
            apply(fx, &state, &mut rt);
        }
        assert!(lock(&dev.calls).is_empty());

        // Cross 07:00 -> preset 1.
        clock.advance(Duration::from_secs(10));
        for fx in update(
            &mut state,
            Msg::PresetScheduleTick(clock.now_local().unwrap()),
        ) {
            apply(fx, &state, &mut rt);
        }
        wait_until(|| lock(&dev.calls).len() == 1);
        assert_eq!(*lock(&dev.calls), vec![PresetId::new("1")]);

        // Cross 17:00 -> preset 3.
        clock.set(datetime!(2026-12-04 16:59:55 +07:00));
        for fx in update(
            &mut state,
            Msg::PresetScheduleTick(clock.now_local().unwrap()),
        ) {
            apply(fx, &state, &mut rt);
        }
        clock.advance(Duration::from_secs(10));
        for fx in update(
            &mut state,
            Msg::PresetScheduleTick(clock.now_local().unwrap()),
        ) {
            apply(fx, &state, &mut rt);
        }
        wait_until(|| lock(&dev.calls).len() == 2);
        assert_eq!(
            *lock(&dev.calls),
            vec![PresetId::new("1"), PresetId::new("3")]
        );
    }

    #[test]
    fn scheduled_preset_failure_adds_notification_centre_entry() {
        let id = DeviceId::lan("fake-sched-fail");
        let entries = vec![PresetScheduleEntry {
            time: ScheduleTime::new(7, 0).unwrap(),
            days: Weekday::ALL.to_vec(),
            preset: 1,
            enabled: true,
        }];
        let (_dir, _tokio, mut state, mut rt) = test_env(&id, 80, entries);
        let dev = RecordingPtz::new(id.clone(), true, Some(Error::Offline { device: None }));
        rt.tiles.devices.insert(id.clone(), TileDevice::ready(dev));

        let clock = FakeClock::new(datetime!(2026-12-04 06:59:55 +07:00));
        let _ = update(
            &mut state,
            Msg::PresetScheduleTick(clock.now_local().unwrap()),
        );
        clock.advance(Duration::from_secs(10));
        for fx in update(
            &mut state,
            Msg::PresetScheduleTick(clock.now_local().unwrap()),
        ) {
            apply(fx, &state, &mut rt);
        }

        let msg = wait_for_msg(&rt);
        assert!(matches!(
            msg,
            Msg::PresetScheduleFailed {
                preset: 1,
                error: Error::Offline { .. },
                ..
            }
        ));
        let _ = update(&mut state, msg);
        assert_eq!(state.notifications.alarms.len(), 1);
        assert_eq!(state.notifications.unread, 1);
        let entry = &state.notifications.alarms[0];
        assert_eq!(entry.device_id, id);
        assert!(
            entry
                .detail
                .as_deref()
                .is_some_and(|d| d.contains("07:00") && d.contains("#1")),
            "{:?}",
            entry.detail
        );
    }

    #[test]
    fn scheduled_preset_missing_on_camera_reports_failure_and_never_moves() {
        let id = DeviceId::lan("fake-sched-missing");
        // The camera lists presets "1" and "3"; the schedule asks for #2.
        let entries = vec![PresetScheduleEntry {
            time: ScheduleTime::new(7, 0).unwrap(),
            days: Weekday::ALL.to_vec(),
            preset: 2,
            enabled: true,
        }];
        let (_dir, _tokio, mut state, mut rt) = test_env(&id, 80, entries);
        let dev = RecordingPtz::new(id.clone(), true, None);
        rt.tiles
            .devices
            .insert(id.clone(), TileDevice::ready(dev.clone()));
        // The preset list was never fetched into the app state: the goto must verify it itself.
        assert!(!state.presets.contains_key(&id));

        let clock = FakeClock::new(datetime!(2026-12-04 06:59:55 +07:00));
        let _ = update(
            &mut state,
            Msg::PresetScheduleTick(clock.now_local().unwrap()),
        );
        clock.advance(Duration::from_secs(10));
        for fx in update(
            &mut state,
            Msg::PresetScheduleTick(clock.now_local().unwrap()),
        ) {
            apply(fx, &state, &mut rt);
        }

        let msg = wait_for_msg(&rt);
        assert!(
            matches!(
                msg,
                Msg::PresetScheduleFailed {
                    preset: 2,
                    error: Error::Protocol(_),
                    ..
                }
            ),
            "{msg:?}"
        );
        assert!(lock(&dev.calls).is_empty(), "a guessed preset was moved");
    }

    #[test]
    fn camera_without_ptz_preset_capability_never_executes_scheduled_goto() {
        let id = DeviceId::lan("fake-no-ptz");
        let entries = vec![PresetScheduleEntry {
            time: ScheduleTime::new(7, 0).unwrap(),
            days: Weekday::ALL.to_vec(),
            preset: 1,
            enabled: true,
        }];
        let (_dir, _tokio, mut state, mut rt) = test_env(&id, 80, entries);
        let dev = RecordingPtz::new(id.clone(), false, None);
        rt.tiles
            .devices
            .insert(id.clone(), TileDevice::ready(dev.clone()));

        let clock = FakeClock::new(datetime!(2026-12-04 06:59:55 +07:00));
        let _ = update(
            &mut state,
            Msg::PresetScheduleTick(clock.now_local().unwrap()),
        );
        clock.advance(Duration::from_secs(10));
        for fx in update(
            &mut state,
            Msg::PresetScheduleTick(clock.now_local().unwrap()),
        ) {
            apply(fx, &state, &mut rt);
        }

        let msg = wait_for_msg(&rt);
        assert!(matches!(
            msg,
            Msg::PresetScheduleFailed {
                error: Error::NotSupported { .. },
                ..
            }
        ));
        assert!(lock(&dev.calls).is_empty());
    }

    #[test]
    fn scheduled_preset_moves_fake_onvif_lan_camera() {
        let id = DeviceId::lan("fake-lan-onvif");
        let entries = vec![PresetScheduleEntry {
            time: ScheduleTime::new(7, 0).unwrap(),
            days: Weekday::ALL.to_vec(),
            preset: 2,
            enabled: true,
        }];
        let fixture = |name: &str| {
            let path = format!(
                "{}/../../tests/fixtures/onvif/{name}",
                env!("CARGO_MANIFEST_DIR")
            );
            std::fs::read_to_string(path).expect("fixture exists")
        };
        let xml = |body: String| {
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/soap+xml; charset=utf-8")
                .set_body_string(body)
        };
        let (_dir, tokio, mut state, mut rt) = test_env(&id, 80, entries);
        let server = tokio.block_on(async {
            let server = MockServer::start().await;
            let routes = [
                ("GetSystemDateAndTime", fixture("system_date_and_time.xml")),
                ("GetDeviceInformation", fixture("device_information.xml")),
                ("GetServices", fixture("services_ezviz_h8c.xml")),
                ("GetProfiles", fixture("profiles_media2.xml")),
                ("GetStreamUri", fixture("stream_uri_media2.xml")),
                ("GetPresets", fixture("presets.xml")),
            ];
            for (action, body) in routes {
                Mock::given(method("POST"))
                    .and(body_string_contains(action))
                    .respond_with(xml(body))
                    .mount(&server)
                    .await;
            }
            Mock::given(method("POST"))
                .and(body_string_contains("GotoPreset"))
                .and(body_string_contains("<tptz:PresetToken>2</tptz:PresetToken>"))
                .respond_with(xml(
                    r#"<env:Envelope xmlns:env="http://www.w3.org/2003/05/soap-envelope" xmlns:tptz="http://www.onvif.org/ver20/ptz/wsdl"><env:Body><tptz:GotoPresetResponse/></env:Body></env:Envelope>"#.into(),
                ))
                .expect(1)
                .mount(&server)
                .await;
            server
        });
        state.cameras[0].onvif_port = server.address().port();
        rt.sync_lan(&state);
        let lan_dev = rt.lan.device(&id).expect("lan device loaded");
        tokio.block_on(async {
            lan_dev.probe().await.expect("probe ok");
        });
        let tile_dev = TileDevice::ready(lan_dev.clone());
        rt.tiles.devices.insert(id.clone(), tile_dev);
        rt.tiles.lan.insert(id.clone(), lan_dev);

        let clock = FakeClock::new(datetime!(2026-12-04 06:59:55 +07:00));
        let _ = update(
            &mut state,
            Msg::PresetScheduleTick(clock.now_local().unwrap()),
        );
        clock.advance(Duration::from_secs(10));
        for fx in update(
            &mut state,
            Msg::PresetScheduleTick(clock.now_local().unwrap()),
        ) {
            apply(fx, &state, &mut rt);
        }

        wait_until(|| {
            tokio.block_on(async {
                server
                    .received_requests()
                    .await
                    .unwrap_or_default()
                    .iter()
                    .any(|r| {
                        std::str::from_utf8(&r.body)
                            .unwrap_or("")
                            .contains("<tptz:PresetToken>2</tptz:PresetToken>")
                    })
            })
        });
        tokio.block_on(async { server.verify().await });
        // The reducer learns where the camera now looks (per-preset detection area).
        camdeck_core::test_support::wait_until(
            "preset reached",
            Duration::from_secs(5),
            Duration::from_millis(10),
            || {
                rt.drain_msgs().iter().any(|m| {
                    matches!(m, Msg::ScheduledPresetReached(d, p) if *d == id && p.as_str() == "2")
                })
            },
        );
    }

    #[test]
    fn scheduled_preset_failure_log_warns_without_serial_or_secret() {
        use std::io::Write;
        use std::sync::mpsc;

        #[derive(Clone, Default)]
        struct Buf(Arc<Mutex<Vec<u8>>>);
        impl Write for Buf {
            fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
                lock(&self.0).extend_from_slice(data);
                Ok(data.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let serial = "FAKE-SERIAL-998877";
        let secret = "SECRET-TOKEN-12345";
        let id = DeviceId::bridge("ezviz", serial);
        let dev = RecordingPtz::new(
            id.clone(),
            true,
            Some(Error::Vendor {
                code: "E99".into(),
                message: format!("failed for {serial} at http://192.0.2.20/ptz token={secret}"),
            }),
        );
        let (tx, rx) = mpsc::channel();
        let n = Notifier {
            tx,
            repaint: Arc::new(|| {}),
        };
        let buf = Buf::default();
        let capture = buf.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::WARN)
            .with_writer(move || capture.clone())
            .finish();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        tracing::subscriber::with_default(subscriber, || {
            rt.block_on(run_scheduled_goto(
                Some(TileDevice::ready(dev)),
                id,
                3,
                ScheduleTime::new(17, 0).unwrap(),
                n,
            ));
        });
        let logged = String::from_utf8(lock(&buf.0).clone()).unwrap();
        assert!(logged.contains("WARN"), "expected warn log: {logged}");
        assert!(
            logged.contains("scheduled PTZ preset failed"),
            "missing message: {logged}"
        );
        assert!(!logged.contains(serial), "leaked serial: {logged}");
        assert!(!logged.contains(secret), "leaked secret: {logged}");
        assert!(
            !logged.contains("192.0.2.20"),
            "leaked host address: {logged}"
        );
        assert!(matches!(
            rx.try_recv(),
            Ok(Msg::PresetScheduleFailed { preset: 3, .. })
        ));
    }
}
