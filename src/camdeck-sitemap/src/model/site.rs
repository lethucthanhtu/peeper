//! `site.json`: the derived map. Rebuilt by Build map; owner edits and names are carried over.

use std::collections::BTreeMap;
use std::mem::discriminant;

use camdeck_geo::grid::{BlindSpot, OccupancyGrid, PackedGrid};
use camdeck_geo::{Estimate, Source};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::file::{self, FileError, Opened, Versioned, pairs, rekey_map};
use super::range::PanRange;
use super::reach::PanReach;
use super::spatial::{Mount, Spatial};
use crate::key::{CameraKey, ViewKey};
use crate::pose::CameraPose;

/// Version of the site file written by this build.
pub const SITE_VERSION: u32 = 1;

/// The camera that sits at `(0, 0)`; +y runs along its home yaw.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    /// The origin camera.
    pub camera: CameraKey,
}

/// A value the owner set by hand. It beats the automatic estimate and stays after a rebuild.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum OwnerEdit {
    /// Lens height above the ground, metres.
    CameraHeight(f32),
    /// Position on the ground plane in site metres.
    CameraPosition([f32; 2]),
    /// Heading in the site frame, degrees.
    CameraYaw(f32),
    /// Horizontal field of view, degrees.
    CameraHfov(f32),
    /// How far the camera sees the ground, metres.
    CameraReach(f32),
}

impl OwnerEdit {
    /// Write the value into `pose`: as an owner-set estimate with no uncertainty, or, for the
    /// reach, as the plain number the owner gave.
    pub(super) fn apply(self, pose: &mut CameraPose) {
        let exact = |value: f32| Estimate {
            value,
            cov: 0.0,
            source: Source::OwnerSet,
        };
        match self {
            Self::CameraHeight(m) => pose.height_m = exact(m),
            Self::CameraYaw(deg) => pose.yaw_deg = exact(deg),
            Self::CameraHfov(deg) => pose.hfov_deg = exact(deg),
            Self::CameraReach(m) => pose.reach_set_m = Some(m),
            Self::CameraPosition(xy) => {
                pose.xy = Estimate {
                    value: xy,
                    cov: [[0.0; 2]; 2],
                    source: Source::OwnerSet,
                };
            }
        }
    }

    /// True when both edits set the same kind of value.
    pub(super) fn same_kind(self, other: Self) -> bool {
        discriminant(&self) == discriminant(&other)
    }
}

/// A blind spot with the name the owner gave it. The `key` is stable across rebuilds (the
/// grid's own `id` is not), so a rename survives.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlindSpotEntry {
    /// Stable key; never reused by another spot.
    pub key: u32,
    /// The owner's name, when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The region as found by the last build.
    pub spot: BlindSpot,
    /// Fields written by a newer version, kept so they are not lost.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The derived map of the site.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SiteFile {
    /// Format version; a value above [`SITE_VERSION`] means the file is read-only.
    pub version: u32,
    /// The camera at `(0, 0)`.
    pub origin: Origin,
    /// Pose of every camera view, with the owner's edits already applied.
    #[serde(with = "pairs")]
    pub cameras: BTreeMap<ViewKey, CameraPose>,
    /// The owner's edits per view, applied again after every rebuild.
    #[serde(default, with = "pairs")]
    pub edits: BTreeMap<ViewKey, Vec<OwnerEdit>>,
    /// Ground and obstacle cells with the cameras that see each.
    pub grid: PackedGrid,
    /// Regions no camera sees, between covered areas.
    #[serde(default)]
    pub blind_spots: Vec<BlindSpotEntry>,
    /// Metres per site unit: how sure the build is of the overall scale.
    pub scale: Estimate<f32>,
    /// How far each PTZ camera was seen to turn, from a panorama sweep before the build. Empty
    /// when no sweep ran; a file from before the sweep existed has none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reach: BTreeMap<CameraKey, PanReach>,
    /// How far each PTZ camera can turn, measured by turning it to both ends (ADR-0074). Empty
    /// until the owner measures one; a file from before the measurement existed has none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ranges: BTreeMap<CameraKey, PanRange>,
    /// Buildings, walls, ground heights and camera mounts (ADR-0073). `None` for a 2D map
    /// until the owner says how a camera is mounted; on a 2D map it holds only those answers.
    /// A build before this section existed keeps it as an unknown field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spatial: Option<Spatial>,
    /// When the map was built, seconds since the Unix epoch.
    pub built_at: u64,
    /// Fields written by a newer version, kept so they are not lost.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Versioned for SiteFile {
    const VERSION: u32 = SITE_VERSION;
}

impl SiteFile {
    /// A fresh build result. Blind spots take the grid's `id` as their key and have no name.
    pub fn new(
        origin: Origin,
        cameras: BTreeMap<ViewKey, CameraPose>,
        grid: PackedGrid,
        blind_spots: Vec<BlindSpot>,
        scale: Estimate<f32>,
        built_at: u64,
    ) -> Self {
        let blind_spots = blind_spots
            .into_iter()
            .map(|spot| BlindSpotEntry {
                key: spot.id,
                name: None,
                spot,
                extra: Map::new(),
            })
            .collect();
        Self {
            version: SITE_VERSION,
            origin,
            cameras,
            edits: BTreeMap::new(),
            grid,
            blind_spots,
            scale,
            reach: BTreeMap::new(),
            ranges: BTreeMap::new(),
            spatial: None,
            built_at,
            extra: Map::new(),
        }
    }

    /// The file as JSON bytes.
    ///
    /// # Errors
    /// [`FileError::Encode`] when serialisation fails; nothing should be written then.
    pub fn to_bytes(&self) -> Result<Vec<u8>, FileError> {
        file::encode(self)
    }

    /// Open a file; a newer version opens read-only.
    ///
    /// # Errors
    /// [`FileError::Malformed`] also when the grid is over the size limit or its planes do not
    /// match its size, so the map never draws from a grid that could not be rebuilt.
    pub fn from_bytes(bytes: &[u8]) -> Result<Opened<Self>, FileError> {
        let opened = file::decode::<Self>(bytes)?;
        OccupancyGrid::try_from(&opened.file.grid)
            .map_err(|e| FileError::Malformed(e.to_string()))?;
        Ok(opened)
    }

    /// Record how far `camera` was seen to turn. Returns `false` and records nothing when the
    /// camera has no view on the map, so a reach never outlives its camera. A field of view an
    /// earlier scan measured stays when this one has none.
    pub fn set_reach(&mut self, camera: CameraKey, reach: PanReach) -> bool {
        if !self.cameras.keys().any(|v| v.camera == camera) {
            return false;
        }
        let reach = reach.or_hfov_of(self.reach.get(&camera));
        self.reach.insert(camera, reach);
        true
    }

    /// Record the measured pan range of `camera`. Returns `false` and records nothing when the
    /// camera has no view on the map, like [`Self::set_reach`].
    pub fn set_range(&mut self, camera: CameraKey, range: PanRange) -> bool {
        if !self.cameras.keys().any(|v| v.camera == camera) {
            return false;
        }
        self.ranges.insert(camera, range);
        true
    }

    /// Record the owner's answer of how `camera` is mounted; [`Mount::Unknown`] takes it back. A
    /// 2D map gets its spatial section with the first answer and loses it with the last. Returns
    /// `false` and records nothing when the camera has no view on the map or nothing changes.
    pub fn set_mount_fact(&mut self, camera: CameraKey, mount: Mount) -> bool {
        let old = self
            .spatial
            .as_ref()
            .and_then(|s| s.mount_facts.get(&camera))
            .unwrap_or(&Mount::Unknown);
        if *old == mount || !self.cameras.keys().any(|v| v.camera == camera) {
            return false;
        }
        let spatial = self.spatial.get_or_insert_default();
        spatial.set_mount_fact(camera, mount);
        if *spatial == Spatial::default() {
            self.spatial = None;
        }
        true
    }

    /// Degrees of pan per generic unit for `camera`: from its measured range, else the default.
    pub fn deg_per_unit(&self, camera: &CameraKey) -> f32 {
        super::range::deg_per_unit(self.ranges.get(camera))
    }

    /// Record an owner edit for `view` and apply it now. An earlier edit of the same kind is
    /// replaced. The edit is kept even when the view has no pose yet.
    pub fn set_edit(&mut self, view: ViewKey, edit: OwnerEdit) {
        if let Some(pose) = self.cameras.get_mut(&view) {
            edit.apply(pose);
        }
        let list = self.edits.entry(view).or_default();
        list.retain(|e| !e.same_kind(edit));
        list.push(edit);
    }

    /// Give a blind spot a name (`None` clears it). False when no spot has that key.
    pub fn rename_blind_spot(&mut self, key: u32, name: Option<String>) -> bool {
        match self.blind_spots.iter_mut().find(|s| s.key == key) {
            Some(entry) => {
                entry.name = name;
                true
            }
            None => false,
        }
    }

    /// The canonical key of a camera changed (twin groups): move its views, edits, reach, range,
    /// mounts and the origin to `new`. Where `new` already has a view, its pose and edits win over the old ones.
    pub fn rekey(&mut self, old: &CameraKey, new: &CameraKey) {
        if self.origin.camera == *old {
            self.origin.camera = new.clone();
        }
        rekey_map(&mut self.cameras, old, new, |_kept, _moved| {});
        if old != new
            && let Some(reach) = self.reach.remove(old)
        {
            self.reach.entry(new.clone()).or_insert(reach);
        }
        if old != new
            && let Some(range) = self.ranges.remove(old)
        {
            self.ranges.entry(new.clone()).or_insert(range);
        }
        if let Some(spatial) = &mut self.spatial {
            spatial.rekey(old, new);
        }
        rekey_map(&mut self.edits, old, new, |kept, moved| {
            for edit in moved {
                if !kept.iter().any(|e| e.same_kind(edit)) {
                    kept.push(edit);
                }
            }
        });
    }
}
