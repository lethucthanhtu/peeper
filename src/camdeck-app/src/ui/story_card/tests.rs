//! Story card and camera graph: the words (en) and the AccessKit tree. Synthetic cameras only.

use std::collections::HashMap;

use eframe::egui;
use egui_kittest::kittest::Queryable;

use camdeck_sitemap::{CameraKey, Class, Likelihood, Node, Story, StoryId, StoryState, ZoneId};

use super::{show, text};
use crate::i18n;
use crate::story::site::{Camera, Hold, Learned, Link, Site};
use crate::ui::theme;

fn key(s: &str) -> CameraKey {
    CameraKey(s.to_owned())
}

fn cam(k: &str, name: &str) -> Camera {
    Camera {
        key: key(k),
        name: name.to_owned(),
        hold: None,
    }
}

/// Gate, Yard and Shed; Yard's zone 7 is known; no links yet.
fn site() -> Site {
    i18n::set_lang(i18n::Lang::En);
    Site {
        stories: Vec::new(),
        cameras: vec![cam("g", "Gate"), cam("s", "Shed"), cam("y", "Yard")],
        links: Vec::new(),
        zones: HashMap::from([(ZoneId(7), key("y"))]),
    }
}

fn story(state: StoryState, toward: Option<&str>, top: Vec<(Node, Likelihood)>) -> Story {
    Story {
        id: StoryId::new(1),
        class: Class::Person,
        linked: false,
        from: key("g"),
        toward: toward.map(key),
        state,
        elapsed_s: 0.0,
        top: top
            .into_iter()
            .map(|(node, band)| camdeck_sitemap::story::RankedNode {
                node,
                share: if band == Likelihood::Likely { 0.6 } else { 0.2 },
                band,
            })
            .collect(),
        candidates: Vec::new(),
    }
}

#[test]
fn title_names_class_and_camera() {
    let words = text::card(&story(StoryState::Overdue, None, vec![]), &site());
    assert_eq!(words.title, "Person left Gate");
}

#[test]
fn learning_shows_k_of_n() {
    let s = story(StoryState::Learning { k: 5, n: 20 }, Some("y"), vec![]);
    assert_eq!(
        text::card(&s, &site()).state,
        "Learning (5 of 20 walk-throughs)"
    );
}

#[test]
fn expected_shows_window_range() {
    let s = story(
        StoryState::Expected { window_s: (8, 15) },
        Some("y"),
        vec![],
    );
    assert_eq!(text::card(&s, &site()).state, "Expected at Yard in 8–15 s");
    let s = story(StoryState::Expected { window_s: (8, 15) }, None, vec![]);
    assert_eq!(text::card(&s, &site()).state, "Expected in 8–15 s");
}

#[test]
fn overdue_wording_is_ordinal() {
    let s = story(
        StoryState::Overdue,
        Some("y"),
        vec![
            (Node::Zone(ZoneId(7)), Likelihood::Likely),
            (Node::LeftSite, Likelihood::Possible),
        ],
    );
    let words = text::card(&s, &site());
    assert!(words.overdue);
    assert_eq!(words.state, "Not seen at Yard in the usual time");
    assert_eq!(
        words.places,
        ["At Yard (likely)", "May have left the site (possible)"]
    );
    assert!(!words.a11y().contains('%'), "{}", words.a11y());
}

#[test]
fn paused_shows_camera_moved_or_slow() {
    let mut site = site();
    site.cameras[0].hold = Some(Hold::Moved);
    let s = story(StoryState::Paused, None, vec![]);
    assert_eq!(
        text::card(&s, &site).state,
        "Gate moved, waiting to re-locate"
    );
    site.cameras[0].hold = Some(Hold::Slow);
    assert_eq!(
        text::card(&s, &site).state,
        "Gate sends too few frames to follow people"
    );
}

#[test]
fn unlinked_pair_says_between_a_and_b() {
    let blind = vec![(Node::BlindSpot(0), Likelihood::Likely)];
    let s = story(StoryState::Learning { k: 1, n: 20 }, Some("y"), blind);
    let mut site = site();
    assert_eq!(
        text::card(&s, &site).places,
        ["Between Gate and Yard (likely)"]
    );
    site.links.push(Link {
        a: key("g"),
        b: key("y"),
        learned: Learned::Linked,
    });
    assert_eq!(text::card(&s, &site).places, ["In a blind spot (likely)"]);
}

#[test]
fn graph_lines_name_links_and_lonely_cameras() {
    let mut site = site();
    site.links.push(Link {
        a: key("g"),
        b: key("y"),
        learned: Learned::Learning { k: 3, n: 20 },
    });
    assert_eq!(
        text::graph_lines(&site),
        [
            "Gate and Yard: Learning (3 of 20 walk-throughs)",
            "Shed: not linked yet",
        ]
    );
}

fn harness(site: Site) -> egui_kittest::Harness<'static> {
    let mut harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(360.0, 520.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui(move |ui| show(ui, &site));
    harness.run();
    harness
}

#[test]
fn cards_are_labelled_groups() {
    let mut site = site();
    site.stories.push(story(
        StoryState::Expected { window_s: (8, 15) },
        Some("y"),
        vec![(Node::Zone(ZoneId(7)), Likelihood::Likely)],
    ));
    let harness = harness(site);
    harness.get_by_role_and_label(
        egui::accesskit::Role::Group,
        "Person left Gate. Expected at Yard in 8–15 s. At Yard (likely)",
    );
    harness.get_by_label(
        "Stories stay in memory only and are cleared after about 10 minutes. Only the map's entry and exit zones, travel times and counts are kept on this PC until you turn tracking off.",
    );
}

#[test]
fn empty_site_says_nobody_is_followed() {
    let harness = harness(site());
    harness.get_by_label("No one is being followed right now.");
    harness.get_by_role_and_label(egui::accesskit::Role::Group, "Cameras");
    harness.get_by_label("Gate: not linked yet");
}

/// A camera name is data: it must never be read as a placeholder of the sentence around it.
fn braces_site() -> Site {
    let mut site = site();
    site.cameras[0].name = "Gate {b} {lo}".to_owned();
    site.cameras[2].name = "Yard {hi} {a} {camera}".to_owned();
    site
}

#[test]
fn title_prints_a_camera_name_with_braces_literally() {
    let s = story(StoryState::Ended, None, vec![]);
    assert_eq!(
        text::card(&s, &braces_site()).title,
        "Person left Gate {b} {lo}"
    );
}

#[test]
fn state_prints_a_camera_name_with_braces_literally() {
    let s = story(
        StoryState::Expected { window_s: (8, 15) },
        Some("y"),
        vec![],
    );
    assert_eq!(
        text::card(&s, &braces_site()).state,
        "Expected at Yard {hi} {a} {camera} in 8–15 s"
    );
}

#[test]
fn places_print_camera_names_with_braces_literally() {
    let blind = vec![(Node::BlindSpot(0), Likelihood::Likely)];
    let s = story(StoryState::Learning { k: 1, n: 20 }, Some("y"), blind);
    assert_eq!(
        text::card(&s, &braces_site()).places,
        ["Between Gate {b} {lo} and Yard {hi} {a} {camera} (likely)"]
    );
}

#[test]
fn link_line_prints_camera_names_with_braces_literally() {
    let mut site = braces_site();
    site.links.push(Link {
        a: key("g"),
        b: key("y"),
        learned: Learned::Linked,
    });
    assert_eq!(
        text::graph_lines(&site)[0],
        "Gate {b} {lo} and Yard {hi} {a} {camera}: linked"
    );
}

#[test]
fn fill_substitutes_in_one_pass_and_keeps_unknown_braces() {
    let vars = [("a", "{b}"), ("b", "x")];
    assert_eq!(text::fill_str("{a} and {b}", &vars), "{b} and x");
    assert_eq!(text::fill_str("{z} {a", &vars), "{z} {a");
    assert_eq!(text::fill_str("{{a}}", &vars), "{{b}}");
    assert_eq!(text::fill_str("no braces – ü", &vars), "no braces – ü");
}
