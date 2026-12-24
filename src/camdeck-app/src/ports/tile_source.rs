//! What the screens read from the running tiles, whoever runs them.

use camdeck_core::caps::Capabilities;
use camdeck_core::frame::{DecodedFrame, TileSize};
use camdeck_core::ids::DeviceId;
use camdeck_media::path::TileView;

use super::cloud::CloudSnapshot;
use super::tile_offers::{AreaOffer, DeviceSheetInfo, OfferedSettings, TileAudio};

/// What the UI reads from the running tiles. Implemented by the composition root.
pub trait TileSource {
    fn view(&self, id: &DeviceId) -> Option<TileView>;
    fn take_frame(&self, id: &DeviceId) -> Option<DecodedFrame>;
    fn set_visible(&self, id: &DeviceId, visible: bool);
    fn set_target(&self, id: &DeviceId, size: TileSize);
    /// Decode only `crop` of the picture, scaled sharp when `sharp` (ADR-0053). Frames then
    /// carry the crop they show in [`DecodedFrame::crop`].
    fn set_zoom_crop(&self, _id: &DeviceId, _crop: camdeck_core::frame::CropRect, _sharp: bool) {}
    fn capabilities(&self, id: &DeviceId) -> Option<Capabilities>;
    /// The last capability probe of the device failed before it could detect PTZ.
    fn ptz_probe_failed(&self, _id: &DeviceId) -> bool {
        false
    }
    /// The PTZ of this LAN tile goes to the matching cloud device.
    fn ptz_via_cloud(&self, _id: &DeviceId) -> bool {
        false
    }
    /// The display name of the bridge that takes this LAN tile's PTZ, when it goes there.
    fn ptz_cloud_name(&self, _id: &DeviceId) -> Option<String> {
        None
    }
    /// The vendor serial of a LAN camera or cloud device, once known.
    fn serial(&self, _id: &DeviceId) -> Option<String> {
        None
    }
    /// The devices of the running bridges and the LAN cameras, for the bridges dialog.
    fn cloud(&self) -> CloudSnapshot {
        CloudSnapshot::default()
    }
    /// Current state of the playback tile, if one is running.
    fn playback_view(&self) -> Option<TileView> {
        None
    }
    /// Next decoded frame of the playback tile, if ready.
    fn take_playback_frame(&self) -> Option<DecodedFrame> {
        None
    }
    /// Physical pixel size of the playback video viewport.
    fn set_playback_target(&self, _size: TileSize) {}
    /// Playback of this LAN camera goes through its matching cloud device.
    fn playback_via_cloud(&self, _id: &DeviceId) -> bool {
        false
    }
    /// The device's playback can be saved as a clip (see [`crate::clip::export_allowed`]).
    fn clip_export(&self, _id: &DeviceId) -> bool {
        false
    }
    /// Whether the tile's stream carries audio and its output works.
    fn audio(&self, _id: &DeviceId) -> TileAudio {
        TileAudio::None
    }
    /// Plays (`on`) or mutes the tile's audio. Muted tiles hold no decoder or output.
    fn set_audio(&self, _id: &DeviceId, _on: bool, _volume: f32) {}
    /// The quick controls the tile's camera offers, in display order.
    fn quick_controls(&self, _id: &DeviceId) -> Vec<camdeck_core::caps::QuickControl> {
        Vec::new()
    }
    /// The detection, night-vision & defence mode settings the tile's camera offers.
    fn camera_settings(&self, _id: &DeviceId) -> OfferedSettings {
        OfferedSettings::default()
    }
    /// Whether the tile's camera shows (and maybe lets Peeper edit) its detection area.
    fn detection_area(&self, _id: &DeviceId) -> Option<AreaOffer> {
        None
    }
    /// What the tile's Device sheet shows; `None` hides the More menu entry.
    fn device_sheet(&self, _id: &DeviceId) -> Option<DeviceSheetInfo> {
        None
    }
    /// Whether the tile's camera has a sub stream, so a live quality can be picked.
    fn live_quality_offered(&self, _id: &DeviceId) -> bool {
        false
    }
}
