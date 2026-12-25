use super::super::hub::PredictionCamera;
use super::*;
use camdeck_geo::estimate::ConfidenceLabel;
use camdeck_sitemap::ZoneId;
pub(super) fn zone_geometry<F: Fn(&CameraKey, &CameraPose) -> bool>(
    exit: Option<ZoneId>,
    entry: ZoneId,
    hub: &Hub,
    context: &GeometryContext<'_, F>,
    window_s: Option<(u32, u32)>,
    learning: bool,
) -> Geometry {
    let zones = hub.engine().zones();
    let Some(entry_view) = zones.view_of(entry) else {
        return Geometry::None;
    };
    let destination = entry_view.camera.clone();
    let destination_point = zone_point(entry, Endpoint::Destination, hub, context);
    if let Err(ZoneFailure::DestinationUnplaced) = destination_point {
        return Geometry::Tray {
            camera: destination,
        };
    }
    let exit_point = exit
        .map(|exit| zone_point(exit, Endpoint::Exit, hub, context))
        .unwrap_or_else(|| Err(ZoneFailure::ExitUnplaced));
    let (entry_point, exit_point) = match (destination_point, exit_point) {
        (Ok(entry_point), Ok(exit_point)) => (entry_point, exit_point),
        (Err(destination_failure), Err(exit_failure)) => {
            let (endpoint, failure) = select_failure(destination_failure, exit_failure);
            return failure_geometry(endpoint, failure, destination, context);
        }
        (Err(failure), Ok(_)) => {
            return failure_geometry(Endpoint::Destination, failure, destination, context);
        }
        (Ok(_), Err(failure)) => {
            return failure_geometry(Endpoint::Exit, failure, destination, context);
        }
    };
    Geometry::Chord(Chord {
        from: exit_point,
        to: entry_point,
        learning,
        widths_m: (!learning)
            .then(|| {
                window_s
                    .map(|window| chord_widths(exit_point, entry_point, window, context.elapsed_s))
            })
            .flatten(),
    })
}

pub(super) fn chord_widths(
    from: [f32; 2],
    to: [f32; 2],
    window_s: (u32, u32),
    elapsed_s: f32,
) -> (f32, f32) {
    let length = (from[0] - to[0]).hypot(from[1] - to[1]);
    let end = (CHORD_END_PER_LENGTH * length * (elapsed_s / window_s.1 as f32).min(1.0))
        .clamp(CHORD_START_HALF_WIDTH_M, CHORD_MAX_HALF_WIDTH_M);
    (CHORD_START_HALF_WIDTH_M, end)
}

fn zone_point<F: Fn(&CameraKey, &CameraPose) -> bool>(
    zone: ZoneId,
    endpoint: Endpoint,
    hub: &Hub,
    context: &GeometryContext<'_, F>,
) -> Result<[f32; 2], ZoneFailure> {
    let zones = hub.engine().zones();
    let unplaced = match endpoint {
        Endpoint::Destination => ZoneFailure::DestinationUnplaced,
        Endpoint::Exit => ZoneFailure::ExitUnplaced,
    };
    let view = zones.view_of(zone).ok_or(unplaced)?;
    let (pose_state, pose) = pose_for_view(view, context.poses).ok_or(unplaced)?;
    if !(context.placed)(&view.camera, pose) {
        return Err(unplaced);
    }
    if !trusted_projection_pose(pose) {
        return Err(ZoneFailure::PoseUntrusted);
    }
    let image_px =
        image_px(&view.camera, view.view, context.cameras).ok_or(ZoneFailure::NoPicture)?;
    let centre = zones
        .zones(view)
        .iter()
        .find(|candidate| candidate.id == zone)
        .map(|candidate| candidate.centre)
        .ok_or(ZoneFailure::ZoneOutOfRange)?;
    let ground = camdeck_sitemap::predict::ground_point(pose_state, image_px, centre)
        .ok_or(ZoneFailure::ZoneOutOfRange)?;
    site_point(ground, pose).ok_or(ZoneFailure::PoseUntrusted)
}

fn failure_geometry<F>(
    endpoint: Endpoint,
    failure: ZoneFailure,
    destination: CameraKey,
    context: &GeometryContext<'_, F>,
) -> Geometry {
    let reason = match failure {
        ZoneFailure::DestinationUnplaced => {
            return Geometry::Tray {
                camera: destination,
            };
        }
        ZoneFailure::ExitUnplaced => GeometryReason::ExitUnplaced,
        ZoneFailure::PoseUntrusted => GeometryReason::PoseUntrusted,
        ZoneFailure::NoPicture => GeometryReason::NoPicture,
        ZoneFailure::ZoneOutOfRange => GeometryReason::ZoneOutOfRange,
    };
    let about = match endpoint {
        Endpoint::Destination => destination.clone(),
        Endpoint::Exit => context.from.clone(),
    };
    Geometry::AtDestination {
        camera: destination,
        reason,
        about,
    }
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

pub(super) fn trusted_projection_pose(pose: &CameraPose) -> bool {
    camdeck_sitemap::predict::trusted_angle(pose.yaw_deg)
        && trusted_site_point(pose)
        && pose.height_m.label() != ConfidenceLabel::Low
        && camdeck_sitemap::predict::trusted_angle(pose.tilt_deg)
        && camdeck_sitemap::predict::trusted_angle(pose.hfov_deg)
        && (0.0..180.0).contains(&pose.hfov_deg.value)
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
