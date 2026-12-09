//! Which recording sources the playback header lists for a camera (UX-39). A LAN camera has
//! its SD card only, so a Cloud chip would be a dead end; a camera of a cloud bridge may have
//! no card, so an SD chip would be too.

use camdeck_core::caps::PlaybackCaps;

/// The sources that exist for the camera: the header draws a chip for each of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listed {
    pub sd: bool,
    pub cloud: bool,
}

impl Listed {
    /// Both sources, for a header that does not know better.
    pub const BOTH: Self = Self {
        sd: true,
        cloud: true,
    };

    /// What exists for a camera with these playback capabilities (`None`: unknown).
    ///
    /// - SD is listed unless the camera reports that it has no SD playback, and always when
    ///   it would be the only source left.
    /// - Cloud is listed when the camera reports a cloud plan, when a matching cloud device
    ///   reaches it (`via_cloud`), or when the day has cloud recordings.
    pub fn of(caps: Option<PlaybackCaps>, via_cloud: bool, cloud_recordings: bool) -> Self {
        let cloud = caps.is_some_and(|c| c.cloud) || via_cloud || cloud_recordings;
        let sd = caps.is_none_or(|c| c.sd) || !cloud;
        Self { sd, cloud }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(sd: bool, cloud: bool) -> Option<PlaybackCaps> {
        Some(PlaybackCaps {
            sd,
            cloud,
            sd_card: None,
        })
    }

    #[test]
    fn a_lan_camera_lists_the_sd_card_only() {
        assert_eq!(
            Listed::of(caps(true, false), false, false),
            Listed {
                sd: true,
                cloud: false
            }
        );
        assert_eq!(
            Listed::of(None, false, false),
            Listed {
                sd: true,
                cloud: false
            }
        );
    }

    #[test]
    fn a_camera_with_a_cloud_lists_both() {
        assert_eq!(Listed::of(caps(true, true), false, false), Listed::BOTH);
        // A matching cloud device, or cloud recordings on the day, are enough.
        assert_eq!(Listed::of(caps(true, false), true, false), Listed::BOTH);
        assert_eq!(Listed::of(caps(true, false), false, true), Listed::BOTH);
    }

    #[test]
    fn a_cloud_only_camera_lists_the_cloud_only() {
        assert_eq!(
            Listed::of(caps(false, true), false, false),
            Listed {
                sd: false,
                cloud: true
            }
        );
    }

    #[test]
    fn a_camera_with_neither_still_lists_the_sd_card() {
        assert_eq!(
            Listed::of(caps(false, false), false, false),
            Listed {
                sd: true,
                cloud: false
            }
        );
    }
}
