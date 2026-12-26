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

struct ResolvedCandidate {
    order: usize,
    node: Node,
    share: f32,
    band: Likelihood,
    target: Target,
    window_s: Option<(u32, u32)>,
}

pub(super) fn story_prediction(
    story: &Story,
    hub: &Hub,
    cameras: &[PredictionCamera<'_>],
    poses: &std::collections::BTreeMap<ViewKey, PoseState>,
    placed: &impl Fn(&CameraKey) -> bool,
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
    let context = GeometryContext {
        cameras,
        poses,
        placed,
        elapsed_s: story.elapsed_s,
        from: &story.from,
    };
    let resolved = resolve_candidates(story, exit, hub);
    let mut chips: Vec<_> = resolved
        .into_iter()
        .take(MAX_CHIPS)
        .map(|candidate| resolved_chip(candidate, story, exit, hub, &context))
        .collect();
    if chips.len() < MAX_CHIPS
        && matches!(
            story.state,
            StoryState::Learning { .. } | StoryState::Expected { .. }
        )
    {
        let existing = chips
            .iter()
            .filter_map(|chip| match &chip.target {
                Target::Camera { camera, view } => Some((camera.clone(), *view)),
                _ => None,
            })
            .collect();
        chips.extend(learning_chips(
            chips.len(),
            exit,
            &existing,
            story,
            hub,
            &context,
        ));
    }
    StoryPrediction {
        from: story.from.clone(),
        id: story.id,
        state: story.state,
        chips,
    }
}

fn resolve_candidates(story: &Story, exit: Option<ZoneId>, hub: &Hub) -> Vec<ResolvedCandidate> {
    let mut zones: Vec<ZoneGroup> = Vec::new();
    let mut resolved = Vec::new();
    for (order, top) in story.candidates.iter().enumerate() {
        let Some(target) = target(top.node, &story.from, hub) else {
            continue;
        };
        if let (Node::Zone(zone), Target::Camera { camera, view }) = (top.node, &target) {
            let Some(exit) = exit else {
                add_zone_group(
                    &mut zones,
                    order,
                    camera.clone(),
                    *view,
                    zone,
                    top.share,
                    None,
                );
                continue;
            };
            let pair_state = hub.engine().transit().state(exit, zone);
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
            resolved.push(ResolvedCandidate {
                order,
                node: top.node,
                share: top.share,
                band: top.band,
                target,
                window_s: None,
            });
        }
    }
    for group in zones {
        let Some(band) = band_for_share(group.share) else {
            continue;
        };
        resolved.push(ResolvedCandidate {
            order: group.order,
            node: Node::Zone(group.strongest_zone),
            share: group.share,
            band,
            target: Target::Camera {
                camera: group.camera,
                view: group.view,
            },
            window_s: group.window,
        });
    }
    rank_resolved(&mut resolved);
    resolved
}

fn rank_resolved(resolved: &mut [ResolvedCandidate]) {
    resolved.sort_by(|left, right| {
        right
            .share
            .total_cmp(&left.share)
            .then(left.order.cmp(&right.order))
    });
}

fn resolved_chip(
    candidate: ResolvedCandidate,
    story: &Story,
    exit: Option<ZoneId>,
    hub: &Hub,
    context: &GeometryContext<'_, impl Fn(&CameraKey) -> bool>,
) -> Chip {
    let ResolvedCandidate {
        node,
        share,
        band,
        target,
        window_s,
        ..
    } = candidate;
    let chord_window = window_s.filter(|_| matches!(story.state, StoryState::Expected { .. }));
    let geometry = match node {
        Node::Zone(entry)
            if matches!(
                story.state,
                StoryState::Expected { .. } | StoryState::Overdue
            ) =>
        {
            if story.state == StoryState::Overdue {
                overdue_geometry(&target, context)
            } else {
                zone_geometry(exit, entry, hub, context, chord_window, false)
            }
        }
        _ => Geometry::None,
    };
    let assessment = if story.state == StoryState::Overdue {
        Assessment::NoWindow
    } else {
        window_s
            .filter(|_| matches!(story.state, StoryState::Expected { .. }))
            .map_or(Assessment::NoWindow, |window_s| Assessment::Ready {
                percent: (share * 100.0).round() as u32,
                window_s,
            })
    };
    Chip {
        target,
        band: Some(band),
        assessment,
        geometry,
    }
}

fn overdue_geometry(
    target: &Target,
    context: &GeometryContext<'_, impl Fn(&CameraKey) -> bool>,
) -> Geometry {
    let Target::Camera { camera, .. } = target else {
        return Geometry::None;
    };
    if !(context.placed)(camera) {
        Geometry::Tray {
            camera: camera.clone(),
        }
    } else {
        Geometry::AtDestination {
            camera: camera.clone(),
            reason: GeometryReason::Overdue,
            about: camera.clone(),
        }
    }
}

fn learning_chips(
    chip_count: usize,
    exit: Option<ZoneId>,
    occupied: &HashSet<(CameraKey, View)>,
    story: &Story,
    hub: &Hub,
    context: &GeometryContext<'_, impl Fn(&CameraKey) -> bool>,
) -> Vec<Chip> {
    let learning = exit
        .into_iter()
        .flat_map(|exit| hub.engine().transit().routes_from(exit).into_iter())
        .filter_map(|(zone, state)| match state {
            PairState::Learning { k, n } => Some((zone, k, n)),
            _ => None,
        })
        .collect();
    select_learning_routes(chip_count, learning, occupied, hub)
        .into_iter()
        .filter_map(|(entry, k, n)| {
            let target = target(Node::Zone(entry), &story.from, hub)?;
            let geometry = zone_geometry(exit, entry, hub, context, None, true);
            Some(Chip {
                target,
                band: None,
                assessment: Assessment::Learning { k, n },
                geometry,
            })
        })
        .collect()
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
    add_zone_group(
        groups,
        order,
        camera,
        view,
        zone,
        share,
        Some(rounded_window(window_s)),
    );
}

fn add_zone_group(
    groups: &mut Vec<ZoneGroup>,
    order: usize,
    camera: CameraKey,
    view: View,
    zone: ZoneId,
    share: f32,
    window: Option<(u32, u32)>,
) {
    if let Some(group) = groups
        .iter_mut()
        .find(|group| group.camera == camera && group.view == view)
    {
        group.share += share;
        if share > group.strongest_share {
            group.strongest_share = share;
            group.strongest_zone = zone;
        }
        group.window = match (group.window, window) {
            (Some((old_lo, old_hi)), Some((lo, hi))) => Some((old_lo.min(lo), old_hi.max(hi))),
            _ => None,
        };
    } else {
        groups.push(ZoneGroup {
            order,
            camera,
            view,
            share,
            strongest_share: share,
            strongest_zone: zone,
            window,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn different_zones_in_one_view_merge_into_one_integrated_chip() {
        let _turn = crate::story::tests::serial();
        let (state, _, hub, _) = crate::story::tests::trained_open_story();
        let mut story = hub
            .stories()
            .iter()
            .find(|story| matches!(story.state, StoryState::Expected { .. }))
            .expect("training leaves an expected story")
            .clone();
        story.id = camdeck_sitemap::StoryId::new(u64::MAX);
        let view = story
            .candidates
            .iter()
            .find_map(|candidate| match candidate.node {
                Node::Zone(zone) => hub.engine().zones().view_of(zone),
                _ => None,
            })
            .expect("the story has a camera destination");
        let zone = story
            .candidates
            .iter()
            .find_map(|candidate| match candidate.node {
                Node::Zone(zone) => Some(zone),
                _ => None,
            })
            .expect("the story has a destination zone");
        let second_zone = hub
            .engine()
            .zones()
            .zones(&view)
            .iter()
            .map(|candidate| candidate.id)
            .find(|candidate| *candidate != zone)
            .expect("the destination view has a second learned zone");
        story.candidates = vec![
            camdeck_sitemap::story::RankedNode {
                node: Node::Zone(zone),
                share: 0.25,
                band: Likelihood::Possible,
            },
            camdeck_sitemap::story::RankedNode {
                node: Node::Zone(second_zone),
                share: 0.30,
                band: Likelihood::Possible,
            },
        ];
        let camera = view.camera.clone();

        let prediction = story_prediction(&story, &hub, &[], &state.sitemap.poses, &|_| true);
        let camera_chips: Vec<_> = prediction
            .chips
            .iter()
            .filter(|chip| {
                matches!(
                    &chip.target,
                    Target::Camera { camera: target, .. } if target == &camera
                )
            })
            .collect();

        assert_eq!(camera_chips.len(), 1);
        assert_eq!(camera_chips[0].band, Some(Likelihood::Likely));
        assert_eq!(camera_chips[0].assessment, Assessment::NoWindow);
        assert_eq!(
            camera_chips[0].geometry,
            Geometry::AtDestination {
                camera,
                reason: GeometryReason::ExitUnplaced,
                about: story.from,
            }
        );
    }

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

    #[test]
    fn grouped_camera_share_survives_the_chip_cap() {
        let camera = CameraKey("yard".into());
        let target = Target::Camera {
            camera: camera.clone(),
            view: View::Home,
        };
        let mut candidates = vec![
            ResolvedCandidate {
                order: 0,
                node: Node::LeftSite,
                share: 0.40,
                band: Likelihood::Possible,
                target: Target::LeftSite,
                window_s: None,
            },
            ResolvedCandidate {
                order: 1,
                node: Node::Indoors,
                share: 0.35,
                band: Likelihood::Possible,
                target: Target::Indoors,
                window_s: None,
            },
            ResolvedCandidate {
                order: 2,
                node: Node::StandingStill,
                share: 0.30,
                band: Likelihood::Possible,
                target: Target::StandingStill,
                window_s: None,
            },
            ResolvedCandidate {
                order: 3,
                node: Node::Zone(ZoneId(7)),
                share: 0.60,
                band: Likelihood::Likely,
                target,
                window_s: Some((8, 15)),
            },
        ];

        rank_resolved(&mut candidates);

        assert!(candidates.iter().take(MAX_CHIPS).any(|candidate| matches!(
            &candidate.target,
            Target::Camera { camera: candidate_camera, .. } if candidate_camera == &camera
        )));
    }

    #[test]
    fn same_view_ready_zones_merge_and_learning_does_not_override_ready_values() {
        let camera = CameraKey("yard".into());
        let mut groups = Vec::new();
        add_ready_candidate(
            &mut groups,
            0,
            camera.clone(),
            View::Home,
            ZoneId(2),
            0.35,
            PairState::Ready {
                window_s: (8.0, 12.0),
                overdue_after_s: 18.0,
                share: 0.35,
            },
        );
        add_ready_candidate(
            &mut groups,
            1,
            camera.clone(),
            View::Home,
            ZoneId(3),
            0.45,
            PairState::Ready {
                window_s: (10.0, 15.0),
                overdue_after_s: 18.0,
                share: 0.45,
            },
        );
        add_ready_candidate(
            &mut groups,
            2,
            camera,
            View::Home,
            ZoneId(4),
            0.9,
            PairState::Learning { k: 19, n: 20 },
        );
        assert_eq!(groups.len(), 1);
        assert!((groups[0].share - 0.8).abs() < 1e-6);
        assert_eq!(groups[0].strongest_zone, ZoneId(3));
        assert_eq!(groups[0].window, Some((8, 15)));
    }

    #[test]
    fn same_view_zones_without_windows_merge_their_shares() {
        let camera = CameraKey("yard".into());
        let mut groups = Vec::new();
        add_zone_group(
            &mut groups,
            0,
            camera.clone(),
            View::Home,
            ZoneId(2),
            0.25,
            None,
        );
        add_zone_group(
            &mut groups,
            1,
            camera.clone(),
            View::Home,
            ZoneId(3),
            0.30,
            None,
        );

        assert_eq!(groups.len(), 1);
        assert!((groups[0].share - 0.55).abs() < 1e-6);
        assert_eq!(groups[0].strongest_zone, ZoneId(3));
        assert_eq!(groups[0].window, None);
    }

    #[test]
    fn zones_of_different_views_on_one_camera_stay_separate() {
        let camera = CameraKey("yard".into());
        let mut groups = Vec::new();
        add_ready_candidate(
            &mut groups,
            0,
            camera.clone(),
            View::Home,
            ZoneId(2),
            0.25,
            PairState::Ready {
                window_s: (8.0, 12.0),
                overdue_after_s: 18.0,
                share: 0.25,
            },
        );
        add_ready_candidate(
            &mut groups,
            1,
            camera.clone(),
            View::Preset(3),
            ZoneId(3),
            0.45,
            PairState::Ready {
                window_s: (10.0, 15.0),
                overdue_after_s: 18.0,
                share: 0.45,
            },
        );

        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].camera, camera);
        assert_eq!(groups[0].view, View::Home);
        assert_eq!(groups[0].share, 0.25);
        assert_eq!(groups[0].strongest_zone, ZoneId(2));
        assert_eq!(groups[0].window, Some((8, 12)));
        assert_eq!(groups[1].view, View::Preset(3));
        assert_eq!(groups[1].share, 0.45);
        assert_eq!(groups[1].strongest_zone, ZoneId(3));
        assert_eq!(groups[1].window, Some((10, 15)));
    }
}
