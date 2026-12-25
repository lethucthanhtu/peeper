use super::super::hub::PredictionCamera;
use super::geometry::zone_geometry;
use super::*;
use camdeck_sitemap::story::{band_for_share, rounded_window};
use camdeck_sitemap::{Node, PairState, StoryState, ViewKey, ZoneId};
use std::collections::HashSet;

struct ZoneGroup {
    order: usize,
    camera: CameraKey,
    view: View,
    share: f32,
    strongest_share: f32,
    strongest_zone: ZoneId,
    window: Option<(u32, u32)>,
}
pub(super) fn story_prediction(
    story: &Story,
    hub: &Hub,
    cameras: &[PredictionCamera<'_>],
    poses: &std::collections::BTreeMap<ViewKey, PoseState>,
    placed: &impl Fn(&CameraKey, &CameraPose) -> bool,
) -> StoryPrediction {
    let exit = hub.engine().exit_zone(story.id);
    if matches!(
        story.state,
        StoryState::Arrived | StoryState::Paused | StoryState::Ended
    ) {
        return StoryPrediction {
            from: story.from.clone(),
            id: story.id,
            state: story.state,
            chips: Vec::new(),
        };
    }
    let mut zones: Vec<ZoneGroup> = Vec::new();
    let mut resolved = Vec::new();
    let ranked = if story.candidates.is_empty() {
        &story.top
    } else {
        &story.candidates
    };
    for (order, top) in ranked.iter().enumerate() {
        let Some(target) = target(top.node, &story.from, hub) else {
            continue;
        };
        if let (Node::Zone(zone), Target::Camera { camera, view }) = (top.node, &target) {
            let Some(pair_state) =
                exit.map(|exit| hub.engine().transit().state(exit, zone))
            else {
                continue;
            };
            add_ready_candidate(
                &mut zones,
                order,
                camera.clone(),
                *view,
                zone,
                top.share,
                pair_state,
            );
        } else {
            resolved.push((order, top.node, top.share, top.band, target, None));
        }
    }
    for group in zones {
        let Some(band) = band_for_share(group.share) else {
            continue;
        };
        resolved.push((
            group.order,
            Node::Zone(group.strongest_zone),
            group.share,
            band,
            Target::Camera {
                camera: group.camera,
                view: group.view,
            },
            group.window,
        ));
    }
    resolved.sort_by_key(|candidate| candidate.0);
    let mut chips = Vec::new();
    for (_, node, share, band, target, merged_window) in resolved.into_iter().take(MAX_CHIPS) {
        let geometry = match node {
            Node::Zone(entry)
                if matches!(
                    story.state,
                    StoryState::Expected { .. } | StoryState::Learning { .. }
                ) =>
            {
                zone_geometry(
                    exit,
                    entry,
                    hub,
                    &GeometryContext {
                        cameras,
                        poses,
                        placed,
                        state: story.state,
                        elapsed_s: story.elapsed_s,
                        from: &story.from,
                    },
                    false,
                )
            }
            _ => Geometry::None,
        };
        chips.push(Chip {
            target,
            band: Some(band),
            assessment: if story.state == StoryState::Overdue {
                Assessment::NoWindow
            } else {
                merged_window
                    .filter(|_| matches!(story.state, StoryState::Expected { .. }))
                    .map_or_else(
                        || assessment(story, node, exit, hub, share),
                        |window_s| Assessment::Ready {
                            percent: (share * 100.0).round() as u32,
                            window_s,
                        },
                    )
            },
            geometry,
        });
    }
    if chips.len() < MAX_CHIPS
        && matches!(
            story.state,
            StoryState::Learning { .. } | StoryState::Expected { .. }
        )
    {
        let mut existing = chips
            .iter()
            .filter_map(|chip| match &chip.target {
                Target::Camera { camera, view } => Some((camera.clone(), *view)),
                _ => None,
            })
            .collect();
        let learning = exit
            .into_iter()
            .flat_map(|exit| hub.engine().transit().routes_from(exit).into_iter())
            .filter_map(|(zone, state)| match state {
                PairState::Learning { k, n } => Some((zone, k, n)),
                _ => None,
            })
            .collect();
        for (entry, k, n) in select_learning_routes(chips.len(), learning, &existing, hub) {
            let Some(target) = target(Node::Zone(entry), &story.from, hub) else {
                continue;
            };
            let geometry = zone_geometry(
                exit,
                entry,
                hub,
                &GeometryContext {
                    cameras,
                    poses,
                    placed,
                    state: story.state,
                    elapsed_s: story.elapsed_s,
                    from: &story.from,
                },
                true,
            );
            let occupied_target = match &target {
                Target::Camera { camera, view } => Some((camera.clone(), *view)),
                _ => None,
            };
            chips.push(Chip {
                target,
                band: None,
                assessment: Assessment::Learning { k, n },
                geometry,
            });
            if let Some(target) = occupied_target {
                existing.insert(target);
            }
        }
    }
    StoryPrediction {
        from: story.from.clone(),
        id: story.id,
        state: story.state,
        chips,
    }
}

fn add_ready_candidate(
    groups: &mut Vec<ZoneGroup>,
    order: usize,
    camera: CameraKey,
    view: View,
    zone: ZoneId,
    share: f32,
    pair_state: PairState,
) {
    let PairState::Ready { window_s, .. } = pair_state else {
        return;
    };
    let window = rounded_window(window_s);
    if let Some(group) = groups
        .iter_mut()
        .find(|group| group.camera == camera && group.view == view)
    {
        group.share += share;
        if share > group.strongest_share {
            group.strongest_share = share;
            group.strongest_zone = zone;
        }
        group.window = Some(group.window.map_or(window, |current| {
            (current.0.min(window.0), current.1.max(window.1))
        }));
    } else {
        groups.push(ZoneGroup {
            order,
            camera,
            view,
            share,
            strongest_share: share,
            strongest_zone: zone,
            window: Some(window),
        });
    }
}

pub(super) fn select_learning_routes(
    chip_count: usize,
    mut routes: Vec<(ZoneId, u32, u32)>,
    occupied: &HashSet<(CameraKey, View)>,
    hub: &Hub,
) -> Vec<(ZoneId, u32, u32)> {
    routes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut selected = occupied.clone();
    routes
        .into_iter()
        .filter(|(zone, ..)| {
            hub.engine()
                .zones()
                .view_of(*zone)
                .is_some_and(|view| selected.insert((view.camera.clone(), view.view)))
        })
        .take(MAX_CHIPS.saturating_sub(chip_count))
        .collect()
}

fn target(node: Node, from: &CameraKey, hub: &Hub) -> Option<Target> {
    match node {
        Node::Zone(zone) => {
            let view = hub.engine().zones().view_of(zone)?;
            Some(Target::Camera {
                camera: view.camera.clone(),
                view: view.view,
            })
        }
        Node::BlindSpot(id) => Some(Target::BlindSpot {
            id,
            near: from.clone(),
        }),
        Node::LeftSite => Some(Target::LeftSite),
        Node::Indoors => Some(Target::Indoors),
        Node::StandingStill => Some(Target::StandingStill),
    }
}

pub(super) fn assessment(
    story: &Story,
    node: Node,
    exit: Option<ZoneId>,
    hub: &Hub,
    share: f32,
) -> Assessment {
    let Some(exit) = exit else {
        return Assessment::NoWindow;
    };
    let Node::Zone(zone) = node else {
        return Assessment::NoWindow;
    };
    match (story.state, hub.engine().transit().state(exit, zone)) {
        (StoryState::Expected { .. }, PairState::Ready { window_s, .. }) => Assessment::Ready {
            percent: (share * 100.0).round() as u32,
            window_s: rounded_window(window_s),
        },
        (StoryState::Learning { .. }, PairState::Learning { k, n }) => {
            Assessment::Learning { k, n }
        }
        _ => Assessment::NoWindow,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn learning_pair_does_not_change_ready_group_share_or_zone() {
        let camera = CameraKey("yard".into());
        let mut groups = Vec::new();
        add_ready_candidate(
            &mut groups,
            0,
            camera.clone(),
            View::Home,
            ZoneId(2),
            0.4,
            PairState::Ready {
                window_s: (8.0, 12.0),
                overdue_after_s: 18.0,
                share: 0.4,
            },
        );
        add_ready_candidate(
            &mut groups,
            1,
            camera,
            View::Home,
            ZoneId(3),
            0.9,
            PairState::Learning { k: 19, n: 20 },
        );

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].share, 0.4);
        assert_eq!(groups[0].strongest_zone, ZoneId(2));
    }
}
