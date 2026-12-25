use super::super::hub::PredictionCamera;
use super::geometry::{site_point, trusted_site_point};
use super::*;
pub(super) fn track_paths(
    camera: &PredictionCamera<'_>,
    poses: &std::collections::BTreeMap<ViewKey, PoseState>,
    placed: &impl Fn(&CameraKey, &CameraPose) -> bool,
) -> Vec<TrackPath> {
    if camera.degraded || !camera.fresh {
        return Vec::new();
    }
    let (Some(view), Some(image_px)) = (camera.view, camera.image_px) else {
        return Vec::new();
    };
    let view_key = ViewKey {
        camera: camera.key.clone(),
        view,
    };
    let Some(pose_state) = poses.get(&view_key) else {
        return Vec::new();
    };
    let PoseState::Known {
        view: pose_view,
        pose,
    } = pose_state
    else {
        return Vec::new();
    };
    if *pose_view != view
        || !camdeck_sitemap::predict::trusted_angle(pose.yaw_deg)
        || !trusted_site_point(pose)
        || !placed(camera.key, pose)
    {
        return Vec::new();
    }

    let Some(pinhole) = camdeck_sitemap::predict::camera_for_prediction(pose_state, image_px)
    else {
        return Vec::new();
    };
    camera
        .tracker
        .ids()
        .filter(|id| camera.tracker.class(*id) == Some(camdeck_sitemap::Class::Person))
        .filter_map(|id| {
            let motion = camera.tracker.motion(id)?;
            let points = camdeck_sitemap::predict::ground_path(&pinhole, image_px, &motion)?;
            let start = camdeck_sitemap::predict::ground_point(pose_state, image_px, motion.foot)?;
            Some(TrackPath {
                camera: camera.key.clone(),
                view,
                start: site_point(start, pose)?,
                points: [
                    site_point(points[0], pose)?,
                    site_point(points[1], pose)?,
                    site_point(points[2], pose)?,
                    site_point(points[3], pose)?,
                ],
            })
        })
        .collect()
}
