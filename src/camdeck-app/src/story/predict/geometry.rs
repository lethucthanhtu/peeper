use super::super::hub::PredictionCamera;
use super::*;
use camdeck_sitemap::ZoneId;
pub(super) fn zone_geometry<F: Fn(&CameraKey, &CameraPose) -> bool>(
    exit: Option<ZoneId>,
    entry: ZoneId,
    hub: &Hub,
    context: &GeometryContext<'_, F>,
    learning: bool,
) -> Geometry {
    let zones = hub.engine().zones();
    let Some(entry_view) = zones.view_of(entry) else {
        return Geometry::None;
    };
    let destination = entry_view.camera.clone();
    let entry_point = match zone_point(entry, hub, context) {
        Ok(point) => point,
        Err(failure) if failure.reason == GeometryReason::ExitUnplaced => {
            return Geometry::Tray {
                camera: destination,
            };
        }
        Err(failure) => {
            return Geometry::AtDestination {
                camera: destination,
                reason: failure.reason,
                about: failure.camera,
            };
        }
    };
    let Some(exit) = exit else {
        return Geometry::AtDestination {
            camera: destination.clone(),
            reason: GeometryReason::ExitUnplaced,
            about: context.from.clone(),
        };
    };
    let exit_point = match zone_point(exit, hub, context) {
        Ok(point) => point,
        Err(failure) => {
            return Geometry::AtDestination {
                camera: destination,
                reason: failure.reason,
                about: failure.camera,
            };
        }
    };
    let mut chord = Chord {
        from: exit_point,
        to: entry_point,
        learning,
        widths_m: None,
    };
    if learning {
        chord.learning = true;
    } else if let StoryState::Expected { window_s: (_, end) } = context.state {
        let length = (chord.from[0] - chord.to[0]).hypot(chord.from[1] - chord.to[1]);
        let end = (CHORD_END_PER_LENGTH * length * (context.elapsed_s / end as f32).min(1.0))
            .clamp(CHORD_START_HALF_WIDTH_M, CHORD_MAX_HALF_WIDTH_M);
        chord.widths_m = Some((CHORD_START_HALF_WIDTH_M, end));
    }
    Geometry::Chord(chord)
}

fn zone_point<F: Fn(&CameraKey, &CameraPose) -> bool>(
    zone: ZoneId,
    hub: &Hub,
    context: &GeometryContext<'_, F>,
) -> Result<[f32; 2], GeometryFailure> {
    let zones = hub.engine().zones();
    let view = zones.view_of(zone).ok_or_else(|| GeometryFailure {
        reason: GeometryReason::ExitUnplaced,
        camera: context.from.clone(),
    })?;
    let fail = |reason| GeometryFailure {
        reason,
        camera: view.camera.clone(),
    };
    let (pose_state, pose) =
        pose_for_view(view, context.poses).ok_or_else(|| fail(GeometryReason::ExitUnplaced))?;
    if !(context.placed)(&view.camera, pose) {
        return Err(fail(GeometryReason::ExitUnplaced));
    }
    if !camdeck_sitemap::predict::trusted_angle(pose.yaw_deg) || !trusted_site_point(pose) {
        return Err(fail(GeometryReason::PoseUntrusted));
    }
    let image_px = image_px(&view.camera, view.view, context.cameras)
        .ok_or_else(|| fail(GeometryReason::NoPicture))?;
    let centre = zones
        .zones(view)
        .iter()
        .find(|candidate| candidate.id == zone)
        .map(|candidate| candidate.centre)
        .ok_or_else(|| fail(GeometryReason::ZoneOutOfRange))?;
    let ground = camdeck_sitemap::predict::ground_point(pose_state, image_px, centre)
        .ok_or_else(|| fail(GeometryReason::ZoneOutOfRange))?;
    site_point(ground, pose).ok_or_else(|| fail(GeometryReason::PoseUntrusted))
}

fn pose_for_view<'a>(
    view: &ViewKey,
    poses: &'a std::collections::BTreeMap<ViewKey, PoseState>,
) -> Option<(&'a PoseState, &'a CameraPose)> {
    let pose_state = poses.get(view)?;
    match pose_state {
        PoseState::Known {
            view: pose_view,
            pose,
        } if *pose_view == view.view => Some((pose_state, pose)),
        _ => None,
    }
}

fn image_px(camera: &CameraKey, view: View, cameras: &[PredictionCamera<'_>]) -> Option<[f32; 2]> {
    cameras
        .iter()
        .find(|candidate| candidate.key == camera)
        .and_then(|candidate| {
            (candidate.view == Some(view))
                .then_some(candidate.image_px)
                .flatten()
        })
}

pub(super) fn trusted_site_point(pose: &CameraPose) -> bool {
    pose.xy.value.iter().all(|value| value.is_finite())
}

pub(super) fn site_point(point: [f32; 2], pose: &CameraPose) -> Option<[f32; 2]> {
    let rotated = camdeck_geo::solve::rotate(
        [f64::from(point[0]), f64::from(point[1])],
        f64::from(pose.yaw_deg.value.to_radians()),
    );
    let site = [
        pose.xy.value[0] + rotated[0] as f32,
        pose.xy.value[1] + rotated[1] as f32,
    ];
    site.iter().all(|value| value.is_finite()).then_some(site)
}
