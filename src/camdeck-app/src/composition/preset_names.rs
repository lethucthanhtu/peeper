//! Preset names a LAN camera borrows from its EZVIZ cloud twin (ADR-0059 addendum).
//!
//! An EZVIZ camera reports its presets over ONVIF with numeric tokens and blank names, while
//! the EZVIZ cloud knows the names the user typed in the EZVIZ app, keyed by the same index.
//! A blank LAN name takes the cloud name of the same index; a name the camera itself reports
//! always stays. The cloud list is read-only, cached per twin for [`NAMES_TTL`] (also after an
//! error, so a failing cloud is not asked again and again) and never read per frame.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::traits::{Device, Preset};
use tokio::sync::Mutex;

use crate::i18n;

/// How long a cloud name list, or a failed read, is reused before the cloud is asked again.
pub(super) const NAMES_TTL: Duration = Duration::from_secs(10 * 60);

/// One cached read of a twin's names: when it was made and the list (`None` after an error).
type Entry = (Instant, Option<Arc<[Preset]>>);

/// The cloud preset names of every twin, shared by all tiles. Cloning shares the cache.
#[derive(Clone, Default)]
pub struct PresetNameCache {
    /// A `tokio` mutex held across the read, so two tiles never ask the cloud at once.
    by_twin: Arc<Mutex<HashMap<DeviceId, Entry>>>,
}

impl PresetNameCache {
    /// The preset list of `twin`, from the cache while it is fresh.
    pub(super) async fn names(&self, twin: &Arc<dyn Device>) -> Option<Arc<[Preset]>> {
        self.names_at(twin, Instant::now()).await
    }

    async fn names_at(&self, twin: &Arc<dyn Device>, now: Instant) -> Option<Arc<[Preset]>> {
        let mut by_twin = self.by_twin.lock().await;
        if let Some((at, list)) = by_twin.get(twin.id())
            && now.saturating_duration_since(*at) < NAMES_TTL
        {
            return list.clone();
        }
        let list = read_names(twin).await;
        by_twin.insert(twin.id().clone(), (now, list.clone()));
        list
    }
}

/// The twin's preset list; `None`, logged without detail, when it has none or the read fails.
async fn read_names(twin: &Arc<dyn Device>) -> Option<Arc<[Preset]>> {
    if !twin
        .capabilities()
        .ptz
        .is_some_and(|p| p.preset_names || p.presets)
    {
        return None;
    }
    match twin.ptz()?.presets().await {
        Ok(list) => Some(list.into()),
        Err(e) => {
            tracing::debug!(
                error = i18n::error_kind(&e),
                "reading cloud preset names failed; the local names stay"
            );
            None
        }
    }
}

/// The cloud twin a LAN tile borrows preset names from, with the shared cache.
#[derive(Clone)]
pub(super) struct NameSource {
    pub(super) twin: Arc<dyn Device>,
    pub(super) cache: PresetNameCache,
}

/// `list` with the cloud names of `src` filled into its blank names, plus the set of preset IDs
/// whose name came from the cloud twin. The cloud is not asked when there is no twin or every
/// name is already set; on a cloud error `list` is unchanged and the borrowed set is empty.
pub(super) async fn with_cloud_names_tracked(
    list: Vec<Preset>,
    src: Option<&NameSource>,
) -> (Vec<Preset>, HashSet<PresetId>) {
    let Some(src) = src else {
        return (list, HashSet::new());
    };
    if list.iter().all(|p| !p.name.trim().is_empty()) {
        return (list, HashSet::new());
    }
    match src.cache.names(&src.twin).await {
        Some(cloud) => borrow_names_tracked(list, &cloud),
        None => (list, HashSet::new()),
    }
}

/// `list` with the cloud names of `src` filled into its blank names. The cloud is not asked
/// when there is no twin or every name is already set; on a cloud error `list` is unchanged.
#[cfg(test)]
pub(super) async fn with_cloud_names(list: Vec<Preset>, src: Option<&NameSource>) -> Vec<Preset> {
    with_cloud_names_tracked(list, src).await.0
}

/// The preset index both sides share: a decimal ONVIF token or EZVIZ cloud index.
fn index_of(p: &Preset) -> Option<u32> {
    p.id.as_str().trim().parse().ok()
}

/// Fills each blank name in `lan` with the non-blank name of the `cloud` preset of the same
/// index, returning the updated list and the IDs whose names were borrowed from `cloud`.
/// A preset with a name, a non-numeric token or no cloud match stays as it is.
pub(super) fn borrow_names_tracked(
    mut lan: Vec<Preset>,
    cloud: &[Preset],
) -> (Vec<Preset>, HashSet<PresetId>) {
    let mut borrowed = HashSet::new();
    for p in &mut lan {
        if !p.name.trim().is_empty() {
            continue;
        }
        let Some(index) = index_of(p) else {
            continue;
        };
        if let Some(c) = cloud
            .iter()
            .find(|c| index_of(c) == Some(index) && !c.name.trim().is_empty())
        {
            p.name.clone_from(&c.name);
            borrowed.insert(p.id.clone());
        }
    }
    (lan, borrowed)
}

#[cfg(test)]
pub(super) fn borrow_names(lan: Vec<Preset>, cloud: &[Preset]) -> Vec<Preset> {
    borrow_names_tracked(lan, cloud).0
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use camdeck_core::caps::{Capabilities, DeviceInfo, PtzCaps};
    use camdeck_core::error::Error;
    use camdeck_core::ids::PresetId;
    use camdeck_core::traits::{BoxFuture, Ptz, PtzVelocity};

    use super::*;

    fn preset(id: &str, name: &str) -> Preset {
        Preset {
            id: PresetId::new(id),
            name: name.into(),
            position: None,
        }
    }

    fn names(list: &[Preset]) -> Vec<&str> {
        list.iter().map(|p| p.name.as_str()).collect()
    }

    #[test]
    fn blank_lan_names_take_the_cloud_name_of_the_same_index() {
        let lan = vec![preset("1", ""), preset("2", " "), preset("3", "")];
        let cloud = [preset("2", "Gate"), preset("1", "Porch")];
        let out = borrow_names(lan, &cloud);
        assert_eq!(names(&out), ["Porch", "Gate", ""]);
        let ids: Vec<&str> = out.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["1", "2", "3"], "ids and order stay the camera's");
    }

    #[test]
    fn a_name_the_camera_reports_stays() {
        let out = borrow_names(vec![preset("1", "Yard")], &[preset("1", "Porch")]);
        assert_eq!(names(&out), ["Yard"]);
    }

    #[test]
    fn a_token_missing_from_the_cloud_list_keeps_its_blank_name() {
        let out = borrow_names(
            vec![preset("7", ""), preset("tok-a", "")],
            &[preset("1", "Porch"), preset("tok-a", "Gate")],
        );
        assert_eq!(names(&out), ["", ""], "no index match, no guess");
    }

    #[test]
    fn a_blank_cloud_name_borrows_nothing() {
        let out = borrow_names(vec![preset("1", "")], &[preset("1", "  ")]);
        assert_eq!(names(&out), [""]);
    }

    /// A cloud twin that counts its preset reads.
    struct Twin {
        id: DeviceId,
        reads: AtomicUsize,
        fails: bool,
        names_cap: bool,
    }

    fn twin(fails: bool, names_cap: bool) -> Arc<Twin> {
        Arc::new(Twin {
            id: DeviceId::new("bridge:ezviz:fake-twin"),
            reads: AtomicUsize::new(0),
            fails,
            names_cap,
        })
    }

    impl Device for Twin {
        fn id(&self) -> &DeviceId {
            &self.id
        }
        fn info(&self) -> DeviceInfo {
            DeviceInfo {
                name: "Twin".into(),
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
                    preset_names: self.names_cap,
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

    impl Ptz for Twin {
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
            self.reads.fetch_add(1, Ordering::SeqCst);
            let fails = self.fails;
            Box::pin(async move {
                if fails {
                    Err(Error::Timeout)
                } else {
                    Ok(vec![preset("1", "Porch")])
                }
            })
        }
        fn goto_preset<'a>(&'a self, _id: &'a PresetId) -> BoxFuture<'a, Result<(), Error>> {
            Box::pin(async { Ok(()) })
        }
    }

    fn source(t: &Arc<Twin>) -> NameSource {
        NameSource {
            twin: t.clone(),
            cache: PresetNameCache::default(),
        }
    }

    #[tokio::test]
    async fn names_are_read_once_and_reused_from_the_cache() {
        let t = twin(false, true);
        let src = source(&t);
        for _ in 0..3 {
            let out = with_cloud_names(vec![preset("1", "")], Some(&src)).await;
            assert_eq!(names(&out), ["Porch"]);
        }
        assert_eq!(t.reads.load(Ordering::SeqCst), 1, "one cloud read");
    }

    #[tokio::test]
    async fn a_stale_entry_is_read_again() {
        let t = twin(false, true);
        let dyn_twin: Arc<dyn Device> = t.clone();
        let cache = PresetNameCache::default();
        let start = Instant::now();
        cache.names_at(&dyn_twin, start).await;
        cache.names_at(&dyn_twin, start + NAMES_TTL / 2).await;
        assert_eq!(t.reads.load(Ordering::SeqCst), 1);
        cache.names_at(&dyn_twin, start + NAMES_TTL).await;
        assert_eq!(t.reads.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_failed_read_keeps_the_local_names_and_is_not_retried() {
        let t = twin(true, true);
        let src = source(&t);
        for _ in 0..3 {
            let out =
                with_cloud_names(vec![preset("1", ""), preset("2", "Yard")], Some(&src)).await;
            assert_eq!(names(&out), ["", "Yard"]);
        }
        assert_eq!(t.reads.load(Ordering::SeqCst), 1, "the failure is cached");
    }

    #[tokio::test]
    async fn the_cloud_is_not_asked_when_every_name_is_set_or_the_twin_lacks_names() {
        let t = twin(false, true);
        let out = with_cloud_names(vec![preset("1", "Yard")], Some(&source(&t))).await;
        assert_eq!(names(&out), ["Yard"]);
        assert_eq!(t.reads.load(Ordering::SeqCst), 0);

        let no_cap = twin(false, false);
        let out = with_cloud_names(vec![preset("1", "")], Some(&source(&no_cap))).await;
        assert_eq!(names(&out), [""]);
        assert_eq!(no_cap.reads.load(Ordering::SeqCst), 0);

        let out = with_cloud_names(vec![preset("1", "")], None).await;
        assert_eq!(names(&out), [""]);
    }

    #[test]
    fn borrow_names_tracked_marks_only_borrowed_ids() {
        let lan = vec![
            preset("1", "CameraName"),
            preset("2", ""),
            preset("3", ""),
        ];
        let cloud = [
            preset("1", "CloudOne"),
            preset("2", "CloudTwo"),
            preset("3", "   "),
        ];
        let (out, borrowed) = borrow_names_tracked(lan, &cloud);
        assert_eq!(names(&out), ["CameraName", "CloudTwo", ""]);
        assert_eq!(borrowed, HashSet::from([PresetId::new("2")]));
    }
}
